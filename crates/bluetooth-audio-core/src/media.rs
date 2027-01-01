use crate::sbc;

pub const SAMPLE_RATE: u32 = 44_100;
pub const FRAME_SAMPLES: u32 = 128;
pub const MAX_FRAME_LENGTH: usize = 118;
/// Joint stereo adds one byte per frame.
const MAX_STREAM_FRAME_LENGTH: usize = MAX_FRAME_LENGTH + 1;
pub const RTP_HEADER: usize = 12;
pub const SBC_HEADER: usize = 1;
pub const MAX_FRAMES_PER_PACKET: u8 = 5;
/// Proven safe transmit SDU ceiling for the exact-target stock L2CAP path.
/// The peer may advertise a larger MTU, but the recovered production sender
/// never submits more than 672 bytes on this firmware.
pub const MAX_TX_SDU: usize = 672;
pub const DEFAULT_SINK_DELAY_100US: u16 = 1_500;
pub const MAX_STARTUP_PACKETS: u8 = 16;
pub const MAX_PACKET: usize =
    RTP_HEADER + SBC_HEADER + MAX_FRAMES_PER_PACKET as usize * MAX_STREAM_FRAME_LENGTH;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MediaError {
    Mtu,
    Complete,
    Buffer,
    Codec,
}

pub struct StreamPacketizer {
    pub sequence: u16,
    pub timestamp: u32,
    pub packets_sent: u32,
    pub frames_sent: u32,
    pub frames_per_packet: u8,
    pub bitpool: u8,
    pub frame_length: u16,
    pace_remainder: u32,
}

impl StreamPacketizer {
    pub fn new(mtu: u16, bitpool: u8, joint: bool) -> Result<Self, MediaError> {
        let frame_length = sbc::frame_length(bitpool, joint).ok_or(MediaError::Codec)?;
        let limit = usize::from(mtu).min(MAX_TX_SDU);
        let mut frames = MAX_FRAMES_PER_PACKET;
        while frames > 1 && RTP_HEADER + SBC_HEADER + frames as usize * frame_length > limit {
            frames -= 1;
        }
        if RTP_HEADER + SBC_HEADER + frame_length > limit {
            return Err(MediaError::Mtu);
        }
        Ok(Self {
            sequence: 1,
            timestamp: 0,
            packets_sent: 0,
            frames_sent: 0,
            frames_per_packet: frames,
            bitpool,
            frame_length: frame_length as u16,
            pace_remainder: 0,
        })
    }

    pub fn packet_length(&self, frames: u8) -> Result<usize, MediaError> {
        if frames == 0 || frames > self.frames_per_packet {
            return Err(MediaError::Buffer);
        }
        Ok(RTP_HEADER + SBC_HEADER + frames as usize * usize::from(self.frame_length))
    }

    /// Writes the RTP/SBC payload header and advances transport counters. The
    /// caller writes exactly `frames` encoded SBC frames after the returned
    /// offset; an encoder failure is terminal for that playback generation.
    pub fn write_header(
        &mut self,
        out: &mut [u8],
        frames: u8,
        marker: bool,
    ) -> Result<usize, MediaError> {
        let length = self.packet_length(frames)?;
        if out.len() < length {
            return Err(MediaError::Buffer);
        }
        out[..RTP_HEADER + SBC_HEADER].fill(0);
        out[0] = 0x80;
        out[1] = 96 | if marker { 0x80 } else { 0 };
        out[2..4].copy_from_slice(&self.sequence.to_be_bytes());
        out[4..8].copy_from_slice(&self.timestamp.to_be_bytes());
        out[8..12].copy_from_slice(&0x4254_5036u32.to_be_bytes());
        out[12] = frames;
        self.packets_sent = self.packets_sent.wrapping_add(1);
        self.frames_sent = self.frames_sent.wrapping_add(frames as u32);
        self.sequence = self.sequence.wrapping_add(1);
        self.timestamp = self.timestamp.wrapping_add(frames as u32 * FRAME_SAMPLES);
        Ok(RTP_HEADER + SBC_HEADER)
    }

    pub fn next_delay_ms(&mut self, frames: u8) -> u32 {
        let timing = self.pace_remainder + frames as u32 * FRAME_SAMPLES * 1000;
        let delay = (timing / SAMPLE_RATE).max(1);
        self.pace_remainder = timing % SAMPLE_RATE;
        delay
    }

    /// Number of complete silent packets used to prime the sink before consuming
    /// the first music sample. This uses the peer's Delay Report when available
    /// and the same bounded fallback as the device-proven tone path.
    pub fn startup_packets(&self, reported_delay_100us: u16) -> u8 {
        let delay = if reported_delay_100us == 0 {
            DEFAULT_SINK_DELAY_100US
        } else {
            reported_delay_100us
        } as u32;
        let packet_samples = self.frames_per_packet as u32 * FRAME_SAMPLES;
        let packet_100us = (packet_samples * 10_000).div_ceil(SAMPLE_RATE).max(1);
        delay
            .div_ceil(packet_100us)
            .clamp(1, MAX_STARTUP_PACKETS as u32) as u8
    }
}

/// What [`PacketClock::poll`] asks of the sender.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Pace {
    /// A packet is due (or overdue): send one, then poll again.
    Send,
    /// The stream is ahead of real time; poll again after this many milliseconds.
    Wait(u32),
}

/// Paces media packets against one anchor on the monotonic clock instead of against the
/// previous packet.
///
/// The sender runs on the Bluetooth owner thread, which the rest of the system can hold up for
/// tens or hundreds of milliseconds. Pacing each packet relative to the last one turns every such
/// stall into audio the sink never gets back: its presentation buffer drains and stays short, and
/// the next stall is heard. Against a fixed anchor, packets that fell behind are owed and sent
/// back to back once the thread runs again, which refills the sink before it runs dry. A stall
/// longer than [`PacketClock::CATCH_UP_LIMIT_MS`] is written off by moving the anchor: the sink
/// has run out by then (its buffer is the 150–230 ms start-up prefill), and sending the whole
/// debt at once would only leave it holding more delay than it asked for. It is filled again to
/// what it held at the start, or the next short stall would be heard as well.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct PacketClock {
    anchor_ms: u32,
    sent_samples: u64,
    /// The lead that a run begins with, and that it gets back at once after a stall.
    lead_ms: u32,
    /// Where the lead goes from there, see [`Self::fill_to`].
    full_ms: u32,
    /// The lead of this moment: when it was last moved, and the milliseconds left over then.
    present_ms: u32,
    moved_ms: u32,
    moved_rest: u32,
    /// When the last packet left.
    last_ms: u32,
    running: bool,
    /// How far behind the sender was at most since the last [`Self::take_worst_lag_ms`], for
    /// diagnostics. What it was forgiven in the same stall counts.
    worst_lag_ms: u32,
    forgiven_ms: u32,
    /// What the sink got at the start in addition to the lead: the start-up silence.
    store_ms: u32,
    /// The current stall has already emptied the sink.
    dry: bool,
    /// How often that happened since the last [`Self::take_gaps`].
    gaps: u32,
    /// The sender starts a broken stream anew, so no stall is written off.
    restarts: bool,
    /// See [`Self::broken`].
    broken: bool,
}

impl PacketClock {
    pub const CATCH_UP_LIMIT_MS: u32 = 400;
    /// AirPods Pro 2 play nothing more after a second without a packet; after about 0.6 seconds
    /// they still did. Nobody knows where in between the limit lies, nor whether there is one while
    /// they still hold music. So this counts however much that is, and it is on the safe side: a
    /// new start is half a second of silence, but without one they may stay silent for good.
    pub const ASLEEP_MS: u32 = 700;
    /// The lead moves by one millisecond in this time. The sender makes every packet at the moment
    /// it leaves, before all other work, so filling the sink at once would stop the whole band for
    /// a good while; and a sink may refuse a flood that it would take as a trickle.
    const MOVE_MS: u32 = 3;
    /// Nobody knows to the millisecond since when the sink plays again. Rather a packet too few.
    const MARGIN_MS: i64 = 15;
    /// Behind by more than this, the lead starts again from what is left of it. Up to here the
    /// missing packets simply go out back to back.
    const SLACK_MS: u32 = 100;

    pub const fn new() -> Self {
        Self::with_lead(0)
    }

    /// Keeps `lead_ms` of music ahead of real time, in addition to at most one packet of rounding.
    /// Catch-up alone only repairs a stall after it happened; this runway lets the sink play
    /// through short owner-thread stalls without relying on the initial silence still being there.
    pub const fn with_lead(lead_ms: u32) -> Self {
        Self {
            anchor_ms: 0,
            sent_samples: 0,
            lead_ms,
            full_ms: lead_ms,
            present_ms: lead_ms,
            moved_ms: 0,
            moved_rest: 0,
            last_ms: 0,
            running: false,
            worst_lag_ms: 0,
            forgiven_ms: 0,
            store_ms: 0,
            dry: false,
            gaps: 0,
            restarts: false,
            broken: false,
        }
    }

    /// For a sender that pauses the stream and starts it again once it is
    /// [`Self::broken`].
    pub const fn that_restarts(mut self) -> Self {
        self.restarts = true;
        self
    }

    /// Lets the lead grow to this much once music flows, or shrink to it: a store of music in the
    /// sink that outlasts longer stalls. Never less than what a run begins with.
    pub fn fill_to(&mut self, full_ms: u32) {
        self.full_ms = full_ms.max(self.lead_ms);
    }

    /// How much more has been sent than could have been played since the first packet of the run.
    /// Below 0: the sender is behind.
    pub fn balance_ms(&self, now_ms: u32) -> i32 {
        if !self.running {
            return 0;
        }
        let elapsed_ms = i64::from(now_ms.wrapping_sub(self.anchor_ms));
        let sent_ms = (self.sent_samples * 1_000 / u64::from(SAMPLE_RATE)) as i64;
        (sent_ms - elapsed_ms).clamp(i32::MIN.into(), i32::MAX.into()) as i32
    }

    /// The same, if it is ahead.
    pub fn ahead_ms(&self, now_ms: u32) -> u32 {
        self.balance_ms(now_ms).max(0) as u32
    }

    /// Whether the sink has run out of sound, if `waiting_ms` of what was sent has not reached it
    /// yet. For that long it could play nothing, so the music is late from now on, and nothing of
    /// it is owed. Sent on top of what is due, it would make the sink hold more than at the start
    /// of the run; AirPods Pro 2 break down when they get too much.
    pub fn forgive(&mut self, now_ms: u32, waiting_ms: u32) -> bool {
        let held_ms = i64::from(self.balance_ms(now_ms)) + i64::from(self.store_ms);
        let elapsed_ms = i64::from(now_ms.wrapping_sub(self.anchor_ms));
        let dry_ms = i64::from(waiting_ms) - held_ms;
        let forgives = self.running && dry_ms > 0;
        if forgives {
            let forgiven_ms = (dry_ms + Self::MARGIN_MS).min(elapsed_ms);
            self.anchor_ms = self.anchor_ms.wrapping_add(forgiven_ms as u32);
            self.forgiven_ms = self.forgiven_ms.saturating_add(forgiven_ms as u32);
        }
        forgives
    }

    fn move_lead(&mut self, now_ms: u32) {
        let passed = self.moved_rest + now_ms.wrapping_sub(self.moved_ms).min(60_000);
        self.moved_ms = now_ms;
        self.moved_rest = passed % Self::MOVE_MS;
        let step = passed / Self::MOVE_MS;
        self.present_ms = if self.present_ms < self.full_ms {
            (self.present_ms + step).min(self.full_ms)
        } else {
            self.present_ms.saturating_sub(step).max(self.full_ms)
        };
    }

    /// Tells how much start-up silence the sink gets before the first packet of a run.
    pub fn set_store(&mut self, store_ms: u32) {
        self.store_ms = store_ms;
    }

    /// Forgets the anchor: the next poll starts real time anew (stream start, resume).
    pub fn reset(&mut self) {
        self.running = false;
        self.sent_samples = 0;
        self.broken = false;
    }

    /// Whether a packet has left since the last [`Self::reset`].
    pub fn running(&self) -> bool {
        self.running
    }

    /// Whether there was a stall in this run that is too long to catch up on, or so long without a
    /// packet that the sink may have fallen asleep.
    /// AirPods Pro 2 play nothing more after a second without music, although they
    /// go on taking packets. A SUSPEND and a new START wake them.
    pub fn broken(&self) -> bool {
        self.broken
    }

    /// Whether a packet is due at `now_ms`. Before the first packet of a run there is no anchor
    /// yet and the answer is always [`Pace::Send`]: time spent skipping tags or waiting for input
    /// before any audio left is nothing the sink is owed.
    pub fn poll(&mut self, now_ms: u32) -> Pace {
        if !self.running {
            return Pace::Send;
        }
        self.move_lead(now_ms);
        let elapsed_us = u64::from(now_ms.wrapping_sub(self.anchor_ms)) * 1_000;
        let sent_us = self.sent_samples * 1_000_000 / u64::from(SAMPLE_RATE);
        let target_us = elapsed_us + u64::from(self.present_ms) * 1_000;
        if sent_us > target_us {
            return Pace::Wait(((sent_us - target_us).div_ceil(1_000)).max(1) as u32);
        }
        if target_us - sent_us > u64::from(Self::SLACK_MS) * 1_000 {
            self.present_ms = self.ahead_ms(now_ms).max(self.lead_ms);
        }
        let lag_ms = (elapsed_us.saturating_sub(sent_us) / 1_000).min(u64::from(u32::MAX)) as u32;
        if lag_ms == 0 {
            self.forgiven_ms = 0;
        }
        let behind_ms = lag_ms.saturating_add(self.forgiven_ms);
        self.worst_lag_ms = self.worst_lag_ms.max(behind_ms);
        // One stall counts once, until nothing of it is left.
        let dry = lag_ms > self.store_ms || self.dry && lag_ms != 0;
        self.gaps += u32::from(dry && !self.dry);
        self.dry = dry;
        if lag_ms > Self::CATCH_UP_LIMIT_MS {
            self.broken = true;
            if !self.restarts {
                self.anchor_ms = now_ms.wrapping_sub(self.store_ms);
                self.sent_samples = 0;
            }
        }
        self.broken |= now_ms.wrapping_sub(self.last_ms) >= Self::ASLEEP_MS;
        Pace::Send
    }

    /// Records a packet of `samples` (per channel) sent at `now_ms`; the first one of a run
    /// anchors the clock.
    pub fn sent(&mut self, now_ms: u32, samples: u32) {
        if !self.running {
            self.anchor_ms = now_ms;
            self.sent_samples = 0;
            self.running = true;
            self.present_ms = self.lead_ms;
            self.moved_ms = now_ms;
            self.moved_rest = 0;
        }
        self.last_ms = now_ms;
        self.sent_samples = self.sent_samples.saturating_add(u64::from(samples));
    }

    pub fn take_worst_lag_ms(&mut self) -> u32 {
        core::mem::take(&mut self.worst_lag_ms)
    }

    /// Stalls that outlasted what the sink held. Counts anything late without [`Self::set_store`].
    pub fn take_gaps(&mut self) -> u32 {
        core::mem::take(&mut self.gaps)
    }
}
