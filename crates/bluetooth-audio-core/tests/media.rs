use canopus_bluetooth_audio_core::media::{MAX_FRAME_LENGTH, MAX_PACKET, StreamPacketizer};

#[test]
fn every_bitpool_has_its_frame_length() {
    for bitpool in 27..=53 {
        for joint in [false, true] {
            let p = StreamPacketizer::new(672, bitpool, joint).unwrap();
            let length = 12 + 2 * usize::from(bitpool) + usize::from(joint);
            assert_eq!(usize::from(p.frame_length), length);
            assert!(length <= MAX_FRAME_LENGTH + 1);
            let frames = usize::from(p.frames_per_packet);
            assert_eq!(
                p.packet_length(p.frames_per_packet),
                Ok(13 + frames * length)
            );
            assert!(13 + frames * length <= 672.min(MAX_PACKET));
        }
    }
}

#[test]
fn a_small_mtu_gets_smaller_packets() {
    let p = StreamPacketizer::new(13 + 2 * 90, 39, false).unwrap();
    assert_eq!(p.frames_per_packet, 2);
}

#[test]
fn packetizes_variable_length_stream_packets() {
    let mut p = StreamPacketizer::new(2_820, 39, false).unwrap();
    assert_eq!(p.frames_per_packet, 5);
    let mut packet = [0u8; MAX_PACKET];
    let payload = p.write_header(&mut packet, 5, true).unwrap();
    assert_eq!(payload, 13);
    assert_eq!(p.packet_length(5).unwrap(), 13 + 5 * 90);
    assert_eq!(packet[1], 96 | 0x80);
    assert_eq!(packet[12], 5);
    assert_eq!(p.sequence, 2);
    assert_eq!(p.timestamp, 640);
    assert!(matches!(p.next_delay_ms(5), 14 | 15));
    assert_eq!(p.startup_packets(1_500), 11);
    assert_eq!(p.startup_packets(0), 11);
    assert_eq!(p.startup_packets(u16::MAX), 16);

    p.write_header(&mut packet, 2, false).unwrap();
    assert_eq!(packet[1], 96);
    assert_eq!(packet[12], 2);
    assert_eq!(p.frames_sent, 7);
    assert_eq!(p.timestamp, 896);
    assert!(p.write_header(&mut packet, 0, false).is_err());
    assert!(p.write_header(&mut packet, 6, false).is_err());
}

#[test]
fn rejects_unsupported_bitpool_or_small_mtu() {
    assert!(StreamPacketizer::new(672, 26, false).is_err());
    assert!(StreamPacketizer::new(672, 54, false).is_err());
    assert!(StreamPacketizer::new(102, 53, false).is_err());
}

use canopus_bluetooth_audio_core::media::{Pace, PacketClock};

/// 640 samples: one five-frame SBC packet, 14.51 ms at 44.1 kHz.
const PACKET: u32 = 640;

#[test]
fn packet_clock_keeps_real_time_on_a_punctual_thread() {
    let mut clock = PacketClock::new();
    // Nothing is owed before the first packet, however long the stream waited for it.
    assert_eq!(clock.poll(1_000), Pace::Send);
    assert_eq!(clock.poll(1_900), Pace::Send);
    clock.sent(1_000, PACKET);
    assert_eq!(clock.poll(1_000), Pace::Wait(15));
    assert_eq!(clock.poll(1_014), Pace::Wait(1));
    assert_eq!(clock.poll(1_015), Pace::Send);
    clock.sent(1_015, PACKET);
    assert_eq!(clock.poll(1_015), Pace::Wait(15));
}

#[test]
fn packet_clock_owes_the_packets_a_stall_held_back() {
    let mut clock = PacketClock::new();
    let mut now = 0u32;
    let mut sent = 0u32;
    // 200 ms in which the owner thread never ran: every packet of it is still owed.
    assert_eq!(clock.poll(now), Pace::Send);
    clock.sent(now, PACKET);
    sent += 1;
    now += 200;
    while clock.poll(now) == Pace::Send {
        clock.sent(now, PACKET);
        sent += 1;
    }
    // 200 ms of audio is 13.8 packets; the stream is back on time, not 200 ms short.
    assert_eq!(sent, 14);
    assert!(clock.take_worst_lag_ms() >= 185);
    assert_eq!(clock.take_worst_lag_ms(), 0);
    // A long run on a thread that only gets to run every 50 ms still delivers real time.
    for _ in 0..200 {
        now += 50;
        while clock.poll(now) == Pace::Send {
            clock.sent(now, PACKET);
            sent += 1;
        }
    }
    let audio_ms = u64::from(sent) * u64::from(PACKET) * 1_000 / 44_100;
    assert!(
        audio_ms >= u64::from(now) && audio_ms <= u64::from(now) + 15,
        "{audio_ms} vs {now}"
    );
}

#[test]
fn packet_clock_writes_off_a_stall_the_sink_cannot_have_survived() {
    let mut clock = PacketClock::new();
    assert_eq!(clock.poll(0), Pace::Send);
    clock.sent(0, PACKET);
    let late = PacketClock::CATCH_UP_LIMIT_MS + 500;
    assert_eq!(clock.poll(late), Pace::Send);
    clock.sent(late, PACKET);
    // Re-anchored at `late`: one packet ahead, not 0.9 s of packets behind.
    assert_eq!(clock.poll(late), Pace::Wait(15));
    // A reset (resume after pause) starts over without a debt as well.
    clock.reset();
    assert_eq!(clock.poll(late + 10_000), Pace::Send);
    clock.sent(late + 10_000, PACKET);
    assert_eq!(clock.poll(late + 10_000), Pace::Wait(15));
}

#[test]
fn packet_clock_builds_and_replenishes_a_bounded_music_runway() {
    let mut clock = PacketClock::with_lead(80);
    let mut sent = 0u32;
    while clock.poll(0) == Pace::Send {
        clock.sent(0, PACKET);
        sent += 1;
        assert!(sent <= 6);
    }
    assert_eq!(sent, 6); // 87 ms, not a whole track queued to the sink.
    assert_eq!(clock.poll(0), Pace::Wait(8));
    // The owner does not run for 60 ms: the already sent music still covers that time.
    assert!(sent * PACKET * 1_000 / 44_100 > 60);
    for now in (60..=6_000).step_by(60) {
        while clock.poll(now) == Pace::Send {
            clock.sent(now, PACKET);
            sent += 1;
        }
        let audio_ms = u64::from(sent) * u64::from(PACKET) * 1_000 / 44_100;
        assert!(audio_ms >= u64::from(now) + 80);
        assert!(audio_ms <= u64::from(now) + 95);
    }
    assert_eq!(clock.take_worst_lag_ms(), 0);
}

#[test]
fn packet_clock_rebuilds_runway_after_reset_and_a_long_stall() {
    let mut clock = PacketClock::with_lead(80);
    let start = u32::MAX - 20;
    for reset in [false, true] {
        if reset {
            clock.reset();
        }
        let mut packets = 0;
        while clock.poll(start) == Pace::Send {
            clock.sent(start, PACKET);
            packets += 1;
            assert!(packets <= 6);
        }
        assert_eq!(packets, 6);
        let late = start.wrapping_add(1_000);
        let mut catchup = 0;
        while clock.poll(late) == Pace::Send {
            clock.sent(late, PACKET);
            catchup += 1;
            assert!(catchup <= 6);
        }
        assert_eq!(catchup, 6);
        assert!(clock.take_worst_lag_ms() > PacketClock::CATCH_UP_LIMIT_MS);
    }
}

#[test]
fn packet_clock_survives_monotonic_wrap() {
    let mut clock = PacketClock::new();
    let start = u32::MAX - 5;
    assert_eq!(clock.poll(start), Pace::Send);
    clock.sent(start, PACKET);
    assert_eq!(clock.poll(start.wrapping_add(15)), Pace::Send);
}

#[test]
fn five_joint_stereo_frames_fit_at_the_highest_bitpool() {
    let mut packet = [0u8; MAX_PACKET];
    let mut stream = StreamPacketizer::new(1024, 53, true).unwrap();
    assert_eq!(stream.frames_per_packet, 5);
    assert_eq!(stream.packet_length(5), Ok(13 + 5 * 119));
    assert_eq!(stream.write_header(&mut packet, 5, true), Ok(13));
}

/// Runs the clock for `for_ms` with a sender that is always there; answers the time after it.
fn play_on(clock: &mut PacketClock, mut now: u32, for_ms: u32, sent: &mut u32) -> u32 {
    let end = now + for_ms;
    while now < end {
        while clock.poll(now) == Pace::Send {
            clock.sent(now, PACKET);
            *sent += 1;
        }
        now += 1;
    }
    now
}

#[test]
fn packet_clock_tells_a_broken_run_from_one_that_catches_up() {
    const STORE: u32 = 160;
    for (stall, broken) in [(300, false), (480, false), (520, true), (1_080, true)] {
        let mut clock = PacketClock::with_lead(80).that_restarts();
        clock.set_store(STORE);
        let mut sent = 0;
        assert!(!clock.running());
        let now = play_on(&mut clock, 5_000, 1_000, &mut sent);
        assert!(clock.running() && !clock.broken());
        // The debt stays as it is: nobody writes it off, whatever is asked meanwhile.
        for late in [stall / 2, stall] {
            clock.poll(now + late);
        }
        assert_eq!(clock.broken(), broken, "after {stall} ms");
        assert_eq!(clock.take_gaps(), u32::from(stall > STORE + 95));
        let lag = clock.take_worst_lag_ms();
        assert!((stall - 96..=stall - 79).contains(&lag), "{stall}: {lag}");
        clock.reset();
        assert!(!clock.running() && !clock.broken());
    }
}

#[test]
fn packet_clock_refills_a_sink_that_ran_dry() {
    const STORE: u32 = 145;
    let packets = |ms: u32| ms * 441 / 10 / PACKET;
    let mut clock = PacketClock::with_lead(80);
    clock.set_store(STORE);
    let mut sent = 0;
    let now = play_on(&mut clock, 1_000, 1_000, &mut sent);
    assert!(sent.abs_diff(packets(1_080)) <= 1);
    // Short enough: the sink plays on, and gets everything that was held back.
    let now = play_on(&mut clock, now + 200, 1_000, &mut sent);
    assert!(sent.abs_diff(packets(2_280)) <= 1);
    assert_eq!(clock.take_gaps(), 0);
    // It ran dry, but everything is still sent.
    let now = play_on(&mut clock, now + 300, 1_000, &mut sent);
    assert!(sent.abs_diff(packets(3_580)) <= 1);
    assert_eq!(clock.take_gaps(), 1);
    assert_eq!(clock.take_gaps(), 0);
    // Written off. Within a moment the sink holds as much as at the start.
    let before = sent;
    let now = play_on(&mut clock, now + 900, 1, &mut sent);
    assert!((sent - before).abs_diff(packets(STORE + 80)) <= 1);
    assert_eq!(clock.take_gaps(), 1);
    // So the next short stall is not heard either.
    let before = sent;
    play_on(&mut clock, now + 200, 1, &mut sent);
    assert!((sent - before).abs_diff(packets(200)) <= 1);
    assert_eq!(clock.take_gaps(), 0);
}

const LEAD: u32 = 80;
const FULL: u32 = 1_000;

/// A clock whose reserve is full, the time then, and the packets sent.
fn filled() -> (PacketClock, u32, u32) {
    let mut clock = PacketClock::with_lead(LEAD).that_restarts();
    clock.set_store(160);
    clock.fill_to(FULL);
    let mut sent = 0;
    let now = play_on(&mut clock, 7_000, 3_000, &mut sent);
    let ahead = clock.ahead_ms(now);
    assert!((FULL - 1..=FULL + 15).contains(&ahead), "{ahead}");
    (clock, now, sent)
}

#[test]
fn packet_clock_fills_the_reserve_little_by_little() {
    let mut clock = PacketClock::with_lead(LEAD).that_restarts();
    clock.fill_to(FULL);
    assert_eq!(clock.ahead_ms(5_000), 0);
    let (mut sent, mut now, mut before) = (0, 5_000, 0);
    for step in 0..60 {
        now = play_on(&mut clock, now, 100, &mut sent);
        let ahead = clock.ahead_ms(now);
        // A third of a second more with every second, up to the full reserve.
        let wanted = (LEAD + (step + 1) * 100 / 3).min(FULL);
        assert!(
            (wanted - 2..=wanted + 16).contains(&ahead),
            "{step}: {ahead}"
        );
        // Never a flood: 80 ms at the start, then a third more than is played.
        let packets = if step == 0 { 16 } else { 10 };
        assert!(sent - before <= packets, "{step}: {}", sent - before);
        before = sent;
    }
    assert_eq!(clock.take_worst_lag_ms(), 0);
}

#[test]
fn packet_clock_plays_through_long_stalls_with_a_reserve() {
    for stall in [90, 300, 500, 680] {
        let (mut clock, now, mut sent) = filled();
        let late = now + stall;
        let before = sent;
        let now = play_on(&mut clock, late, 1, &mut sent);
        // The sink never ran out, and nobody notices anything.
        assert!(!clock.broken(), "{stall}");
        assert_eq!((clock.take_gaps(), clock.take_worst_lag_ms()), (0, 0));
        // A short debt is paid at once, a long one little by little.
        if stall < 100 {
            assert!(clock.ahead_ms(now) >= FULL - 1, "{stall}");
        } else {
            assert!(sent - before <= 7, "{stall}: {}", sent - before);
        }
        let now = play_on(&mut clock, now, 3 * stall + 50, &mut sent);
        assert!(clock.ahead_ms(now) >= FULL - 1, "{stall}");
    }
}

#[test]
fn packet_clock_wakes_a_sink_that_got_nothing_for_too_long() {
    let (mut clock, now, _) = filled();
    clock.poll(now + PacketClock::ASLEEP_MS);
    // It may still hold music, but it may as well have stopped listening.
    assert!(clock.broken());
    assert_eq!(clock.take_gaps(), 0);
    clock.reset();
    assert!(!clock.broken());
    assert_eq!(clock.ahead_ms(now), 0);
}

/// Runs the clock and a sink that plays what it gets, until `until_ms` for now. Answers the most
/// that it held.
fn feed(clock: &mut PacketClock, from: u32, to: u32, until_ms: &mut f64) -> f64 {
    let mut most = 0.0_f64;
    for now in from..to {
        loop {
            let pace = clock.poll(now);
            let pace = if clock.forgive(now, 0) {
                clock.poll(now)
            } else {
                pace
            };
            if pace != Pace::Send {
                break;
            }
            clock.sent(now, PACKET);
            *until_ms = until_ms.max(f64::from(now)) + f64::from(PACKET) / 44.1;
            most = most.max(*until_ms - f64::from(now));
        }
    }
    most
}

#[test]
fn packet_clock_never_gives_a_sink_more_than_at_the_start() {
    const STORE: u32 = 160;
    let full = f64::from(STORE + LEAD) + 15.0;
    // While the radio is gone somebody looks at the clock all the time, and not if the band stalls.
    for (stall, looks) in [50, 200, 260, 330, 400, 470]
        .into_iter()
        .flat_map(|stall| [(stall, false), (stall, true)])
    {
        let mut clock = PacketClock::with_lead(LEAD).that_restarts();
        clock.set_store(STORE);
        let mut until = f64::from(9_000 + STORE);
        assert!(feed(&mut clock, 9_000, 10_000, &mut until) <= full);
        // Again and again, so that nothing may add up.
        for from in [10_000, 11_000, 12_000] {
            for now in (from..from + stall).step_by(25).filter(|_| looks) {
                clock.poll(now);
                clock.forgive(now, 0);
            }
            let most = feed(&mut clock, from + stall, from + 1_000, &mut until);
            assert!(most <= full, "{stall}: {most}");
            // And not much less, so that the next stall is not heard sooner.
            let held = until - f64::from(from + 999);
            assert!(held >= f64::from(STORE + LEAD - 30), "{stall}: {held}");
            assert!(!clock.broken());
            // How long it was is told all the same.
            let behind = (clock.take_worst_lag_ms() + LEAD).max(LEAD);
            let wanted = stall.max(LEAD);
            assert!(
                (wanted - 15..=wanted).contains(&behind),
                "{stall}: {behind}"
            );
        }
        assert_eq!(clock.take_gaps(), if stall > STORE + LEAD { 3 } else { 0 });
    }
    // What is still on its way arrives as well: 174 ms here. Only the rest is due.
    let mut clock = PacketClock::with_lead(LEAD).that_restarts();
    clock.set_store(STORE);
    assert!(!clock.forgive(9_000, 174));
    let mut until = f64::from(9_000 + STORE);
    feed(&mut clock, 9_000, 10_000, &mut until);
    assert!(clock.forgive(10_450, 174));
    assert_eq!(clock.balance_ms(10_450), 174 + 15 - STORE as i32);
    assert!(!clock.forgive(10_450, 174));
}

#[test]
fn packet_clock_empties_the_reserve_without_a_hole() {
    let (mut clock, mut now, _) = filled();
    clock.fill_to(0); // Less than a run begins with is not possible.
    let mut last = now;
    let mut longest = 0;
    for _ in 0..3_000 {
        while clock.poll(now) == Pace::Send {
            clock.sent(now, PACKET);
            longest = longest.max(now - last);
            last = now;
        }
        now += 1;
    }
    assert!(longest <= 24, "{longest}");
    let ahead = clock.ahead_ms(now);
    assert!((LEAD - 1..=LEAD + 15).contains(&ahead), "{ahead}");
    // And up again.
    clock.fill_to(500);
    let now = play_on(&mut clock, now, 1_400, &mut 0);
    let ahead = clock.ahead_ms(now);
    assert!((499..=515).contains(&ahead), "{ahead}");
}

#[test]
fn packet_clock_begins_every_run_with_the_short_lead() {
    let (mut clock, now, _) = filled();
    clock.reset();
    let mut sent = 0;
    while clock.poll(now) == Pace::Send {
        clock.sent(now, PACKET);
        sent += 1;
    }
    assert_eq!(sent, 6);
}
