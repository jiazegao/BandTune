#!/usr/bin/env python3
"""What somebody hears of the player's music, with a radio chip that has a queue of its own.

The other scenarios count packets and receipts. Here the chip between the band and the headphones is there as well: it
holds 8 packets, the band's program counts them, a receipt only says that the chip has taken a packet, and an answer to
the headphones waits behind the music. Every frame of sound carries its song and its place in it, so what is heard can
be read as (song, from, to). Both come from a review that showed that the headphones could fall
asleep unnoticed, and that a new quality repeated music while the storage was busy.

usage: band10_player_air.py [RANDOM SESSIONS]   default 32; environment as for band10_player_bench.py
       band10_player_air.py --seed N            one session with everything that happened in it
"""
import os, random, struct, subprocess, sys, time, unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from band10_player_hard import *
from band10_player_hard import Hard

FRAME = 128 / 44.1  # milliseconds
QUALITY = {118: 53, 90: 39, 74: 31}


class Chip(Hard):
    """The record of the link is where bt_packets_in_radio looks for it: two half-words from the table, the
    count at 0x10.
    """
    RECORD, LINK, ROOM = 0x200D7100, 0x81, 8  # how many milliseconds the headphones take, if that is limited
    counted = True
    takes = None

    def setUp(self):
        super().setUp()
        self.inside, self.outside, self.reports, self.sending, self.gone_until, self.plays_until, self.turn = [], [], 0, False, 0, 0, 0
        self.uc.mem_write(self.RECORD - 0x20, bytes(0x60))
        self.counted and self.w(0x200D6110, self.RECORD)
        self.uc.mem_write(self.RECORD + 8, struct.pack('<H', self.LINK))
        self.uc.mem_write(self.RECORD + 0xC, b'\1')

    def count(self, by):
        n, = struct.unpack('<H', self.rd(self.RECORD + 0x10, 2))
        self.uc.mem_write(self.RECORD + 0x10, struct.pack('<H', n + by))

    def packet_out(self, buf):
        total, offset, cid = struct.unpack('<HHH', self.rd(buf, 6))
        data = self.rd(buf + 4 + offset, total - offset)
        self.give(buf)
        psm, _, h, up = self.channels[cid]
        if not up:
            self.assertIsNotNone(self.cancels, 'sent on a closed channel')
            return
        self.outside.append((cid, psm, h, data))
        self.feed()

    def is_signalling(self, cid, h):
        return cid == min(c for c, v in self.channels.items() if v[0] == 0x19 and v[2] is h and v[3])

    def feed(self):
        """The Bluetooth task hands over what the chip has room for, as far as it knows."""
        while self.outside and len(self.inside) + self.reports < self.ROOM and not self.frozen:
            cid, psm, h, data = self.outside.pop(0)
            if not self.channels[cid][3]:
                continue
            self.inside.append((cid, psm, h, data))
            self.count(1)
            if psm == 0x19 and not self.is_signalling(cid, h):
                self.at(
                    0, lambda cid=cid: self.event(cid, 8, struct.pack('<3H', cid, self.LINK, 1) + bytes(6))
                )
        self.radio()

    def radio(self):
        if self.sending or not self.inside:
            return
        self.sending = True
        if self.now < self.gone_until:
            self.at(self.gone_until - self.now, self.try_again)
        elif self.full_for() > 0:
            self.at(self.full_for(), self.try_again)
        else:
            self.at(self.air_ms(self.inside[0][3]), self.left)

    def air_ms(self, data):
        return 4

    def full_for(self):
        """Headphones that are full let the radio wait until they have played a packet."""
        cid, psm, h, _ = self.inside[0]
        if not self.takes or psm == 0x17 or self.is_signalling(cid, h):
            return 0
        if self.turn != len(h.turns):
            self.turn, self.plays_until = len(h.turns), 0
        return round(self.plays_until - self.now - self.takes)

    def try_again(self):
        self.sending = False
        self.radio()

    def left(self):
        self.sending = False
        if self.now < self.gone_until:
            self.radio()
            return
        cid, psm, h, data = self.inside.pop(0)
        self.reports += 1
        self.at(0, self.report)
        self.radio()
        if not self.channels[cid][3]:
            return
        if psm == 0x19 and not self.is_signalling(cid, h):
            self.plays_until = max(self.plays_until, self.now) + 5 * FRAME
        answer = (
            h.control_reply(data)
            if psm == 0x17
            else h.reply(data)
            if self.is_signalling(cid, h)
            else h.hear(self.now, data)
        )
        if answer:
            self.at(15, lambda: self.event(cid, 7, struct.pack('<HHHH', 4 + len(answer), 4, cid, 0) + answer))

    def report(self):
        """What has left reaches the Bluetooth task, unless that one stands still."""
        if self.reports and not self.frozen:
            self.count(-self.reports)
            self.reports = 0
            self.feed()

    def step(self):
        self.report()
        super().step()
        self.report()
        self.frozen or self.feed()

    def hole(self, ms):
        self.gone_until = max(self.gone_until, self.now + ms)


class Air(Chip):
    # these scenarios are about the second that lies ready in the headphones; AsItComes is about AirPods, that
    # cannot take it
    kept = 2

    def setUp(self):
        super().setUp()
        self.at_byte, self.parts, self.index = {}, [], 0
        self.leave_out_the_sound()

    # --- a frame of sound is its song and its place
    def encode(self):
        music = self.r(1) >= 0x3C000000
        to, size = self.r(3), self.w(self.sp())
        self.uc.mem_write(
            to,
            struct.pack(
                '<4sII', b'SONG' if music else b'none', len(self.parts), self.index
            ).ljust(size, b'\0')
        )
        self.index += music
        return size

    def f_open(self):
        fd = super().f_open()
        self.at_byte[fd] = 0
        return fd

    def f_seek(self):
        fd = self.r(0)
        at = super().f_seek()
        self.at_byte[fd] = at
        return at

    # 40 bytes are a millisecond
    def begins(self, name):
        super().begins(name)
        fd = max(f for f, v in self.fds.items() if '/s0' in v[0])
        self.parts.append((int(name[-7:-4]), self.at_byte.get(fd, 0) / 40))
        self.index = 0

    def runs(self, h):
        """[since when, until when, song, from, to]. The headphones sound from the first packet after a START
        on, the silence that goes ahead included; a pause throws the rest away.
        """
        runs, turns = [], h.turns + [('now', self.now, len(h.heard))]
        for (what, _, first), (_, until, last) in zip(turns, turns[1:]):
            t = None
            for at, d in h.heard[first:last] if what == 'start' else ():
                t = at if t is None else max(t, at)
                for f in frames_in(d):
                    kind, part, n = struct.unpack('<4sII', f[:12])
                    if t < until and kind == b'SONG':
                        song, begin = self.parts[part - 1]
                        at_ms = begin + n * FRAME
                        last_run = runs[-1] if runs else None
                        if (
                            last_run
                            and last_run[2] == song
                            and abs(t - last_run[1]) < 1
                            and abs(at_ms - last_run[4]) < 1
                        ):
                            last_run[1], last_run[4] = t + FRAME, at_ms + FRAME
                        else:
                            runs.append([t, t + FRAME, song, at_ms, at_ms + FRAME])
                    t += FRAME
        return runs

    def in_words(self, h):
        return ' | '.join(
            f'{a / 1000:.2f}..{b / 1000:.2f} song {s}: {x:.0f} to {y:.0f}' for a, b, s, x, y in self.runs(h)
        )

    def breaks(self, h):
        """[(silence, step in the song)] between the parts that were heard. A step of 0: nothing is lost and
        nothing comes twice.
        """
        runs = self.runs(h)
        return [
            (round(b[0] - a[1]), round(b[3] - a[4]) if a[2] == b[2] else None) for a, b in zip(runs, runs[1:])
        ]

    def playing(self, seconds=30, songs=3, wait=6000, **more):
        h = self.session(headphones=Headphones(**more), songs=songs, seconds=seconds)
        self.play_pause()
        self.wait(wait)
        return h

    def page_number(self, name):
        self.go(INFO)
        t = self.texts()
        return int(t[t.index(name) + 1].split()[0])

    def quality(self, h):
        return QUALITY[len(frames_in(h.media[-1][1])[0])]

    def hears(self, h):
        """The song and the place in it that sound right now; the last ones if nothing does."""
        since, until, song, at, _ = next(r for r in reversed(self.runs(h)) if r[0] <= self.now)
        return song, at + min(self.now, until) - since

    def song_and_second(self):
        """The song and the second that the first page tells."""
        self.go(PLAYER)
        t = self.texts()
        return int(t[0].split()[-1]), next(int(x[0]) * 60 + int(x[2:]) for x in t if x[1:2] == ':')

    def test_airpods_break_down_with_a_second_of_music(self):
        """As on a real band: half a second or one, and the AirPods stop at once, while the band plays on.
        Back at 0 seconds a pause and a new start bring them back.
        """
        self.kept = 0
        h = self.playing(wait=3000)
        self.assertFalse(h.broke)
        silent = lambda: (self.wait(1500), len(h.heard), self.wait(2000), len(h.heard))[1::2]
        same = lambda pair: self.assertEqual(*pair)
        for says in ('0.5 s', '1 s', '0 s'):
            self.go(SOUND)
            self.press('Kept ready')
            self.assertTrue(self.says(says), self.show())
            same(silent())
            self.assertTrue(h.broken)
            self.go(PLAYER)
            self.assertTrue(self.says('Playing'), self.show())
        self.wait(1500)
        self.play_pause()
        self.wait(1500)
        self.play_pause()
        self.plays(h, 'after a pause and a new start', 3000)
        self.assertEqual((h.broken, h.broke), (False, 1))
        self.finish()

    def test_the_band_and_the_radio_pause_one_after_the_other(self):
        """Neither lasts long enough to put the headphones to sleep. Together they do, and then nobody heard
        anything any more.
        """
        self.one_after_the_other(
            (600, 600, 500, 1), (600, 300, 800, 1), (400, 400, 700, 1), (250, 200, 880, 1)
        )

    def test_a_long_pause_of_the_one_and_a_short_one_of_the_other(self):
        self.one_after_the_other((800, 700, 400, 1), (300, 300, 850, 1))

    def test_two_short_pauses_one_after_the_other(self):
        self.one_after_the_other((300, 300, 300, 0), (400, 300, 250, 0), (100, 0, 600, 0))

    def one_after_the_other(self, *each):
        for still, since, gone, anew in each:
            self.setUp()
            h = self.playing()
            starts = self.starts(h)
            self.block(still)
            self.at(since, lambda: self.hole(gone))
            self.wait(max(still, since + gone) + 1500)
            self.plays(h, f'stands still {still} ms, radio gone {gone} ms from {since} on', 2000)
            self.assertEqual(self.starts(h) - starts, anew, (still, since, gone))
            anew or self.assertEqual(self.breaks(h), [])
            self.finish()

    def test_pauses_of_the_radio(self):
        """What the reserve can bridge is not heard. After more the song goes on where the headphones stopped,
        and the page tells how long the radio was gone.
        """
        self.radio_is_gone((300, 0), (600, 0), (670, 0))

    def test_long_pauses_of_the_radio(self):
        self.radio_is_gone((720, 1), (1100, 1), (2600, 1))

    def radio_is_gone(self, *each):
        for gone, anew in each:
            self.setUp()
            h = self.playing()
            starts = self.starts(h)
            self.hole(gone)
            self.wait(gone + 3000)
            self.assertEqual(self.starts(h) - starts, anew, gone)
            told = self.page_number('Radio pause')
            self.assertTrue(min(gone, 1450) - 15 < told < gone + 15, told)
            found = self.breaks(h)
            if anew:
                self.assertEqual(len(found), 1, found)
                self.assertLess(found[0][0], max(0, gone - 1100) + 700)
                self.assertTrue(-60 < found[0][1] < 200, found)
            else:
                self.assertEqual(found, [], gone)
            self.finish()

    def test_a_pause_of_the_band_is_none_of_the_radio(self):
        for still, since, gone in ((300, 0, 0), (650, 0, 0), (2000, 0, 0), (850, 0, 300), (850, 700, 300)):
            self.setUp()
            h = self.playing()
            self.block(still)
            self.at(since, lambda: self.hole(gone))
            self.wait(still + 3000)
            self.assertLess(self.page_number('Radio pause'), gone + 60, 'that was the band and not the radio')
            self.finish()

    def test_a_radio_that_pauses_again_and_again(self):
        """What is heard costs quality, as long as it goes on."""
        self.again_and_again((1000, 4500, True))

    def test_a_radio_that_pauses_quickly_again_and_again(self):
        self.again_and_again((400, 900, True))

    def test_what_the_reserve_bridges_costs_no_quality(self):
        self.again_and_again((250, 600, False))

    def test_what_the_reserve_bridges_easily_costs_no_quality(self):
        self.again_and_again((150, 300, False))

    def again_and_again(self, *each):
        for gone, every, lower in each:
            self.setUp()
            h = self.playing(songs=2)
            end = self.now + 40000
            while self.now < end:
                self.hole(gone)
                self.wait(every)
            self.assertEqual(self.quality(h) < 53, lower, (gone, every))
            lower or self.assertEqual((self.breaks(h), self.starts(h)), ([(0, None)], 1))
            self.finish()

    def test_another_quality_while_the_storage_is_busy(self):
        """The next packet has it, without a break and without any file."""
        for self.kept, busy, after, taps in (
            (0, 0, 0, 1), (0, 300, 10, 1), (0, 2500, 100, 2), (2, 1000, 100, 2), (2, 2500, 300, 1)
        ):
            self.setUp()
            h = self.playing()
            self.go(SOUND)
            busy and self.storage_busy(busy)
            self.wait(after)
            for _ in range(taps):
                self.press('Quality')
                self.wait(20)
            changed = len(h.media)
            self.wait(100)
            self.assertEqual(self.quality(h), (31, 39)[taps - 1], 'the next packets have it')
            self.assertLess(changed, len(h.media))
            self.wait(busy + 3000)
            self.assertEqual(
                (self.breaks(h), self.starts(h), self.file_number(), len(self.played)), ([], 1, 1, 1)
            )
            self.finish()

    def test_play_right_after_the_last_song_is_no_restart(self):
        """The stream still runs then, but has carried nothing for a while. It is paused and started like for
        any other song.
        """
        for ms in (300, 700, 950, 1300, 1800):
            self.setUp()
            h = self.session(songs=1, seconds=8)
            self.play_pause()
            self.until(lambda: self.title == 'Player', 12000, 'the end')
            self.wait(max(0, round(h.media[-1][0] + ms - self.now)))
            self.play_pause()
            self.plays(h, f'Play after {ms} ms', 2500)
            self.assertEqual((self.page_number('Restarts'), self.page_number('Gaps')), (0, 0))
            self.assertEqual(self.runs(h)[-1][2:4], [1, 0])
            self.finish()

    def test_headphones_that_cannot_be_paused(self):
        """A pause that is never answered takes 3 seconds. Once is enough to know it."""
        for pause, silence in (('refuse', (100, 100)), ('silent', (3300, 100))):
            self.setUp()
            h = self.playing(songs=4, pause=pause, quiet=0)
            for n, most in enumerate(silence):
                media = len(h.media)
                self.go(PLAYER)
                self.press('/next.bin')
                self.wait(8000)
                t = [a for a, _ in h.media[media - 1:]]
                self.assertLess(max(b - a for a, b in zip(t, t[1:])), most, (pause, n))
                self.assertTrue(self.says(f'Tone {n + 2}', 'Playing'), self.show())
            self.plays(h, pause, 2000)
            self.finish()

    def test_a_radio_that_is_gone_for_many_seconds(self):
        """A pause stays unanswered then. That must not make the player believe that these headphones never
        answer one, and leave them asleep the next time.
        """
        self.gone_for(3500, 5000)

    def test_a_radio_that_is_gone_for_very_long(self):
        self.gone_for(7000, 9000)

    def gone_for(self, *each):
        for gone in each:
            self.setUp()
            h = self.playing(songs=4)
            self.hole(gone)
            self.wait(gone + 9000)
            self.go(PLAYER)
            self.says('Playing') or self.play_pause()
            self.plays(h, f'after {gone} ms without a radio', 4000)
            starts = self.starts(h)
            self.block(1000)
            self.wait(3000)
            self.plays(h, f'and then the band stood still, after {gone} ms', 2000)
            self.assertEqual(self.starts(h) - starts, 1)
            self.go(PLAYER)
            media = len(h.media)
            self.press('/next.bin')
            self.wait(2500)
            self.plays(h, 'and then Next', 1500)
            self.finish()

    # --- the headphones have a second of music, so the listener is behind what is sent
    def near_the_end(self, ms, songs=3):
        """So long before the last sound of the first song is heard. Its last packet left more than a second
        before that.
        """
        h = self.session(songs=songs, seconds=8)
        self.play_pause()
        self.until(lambda: h.heard, 3000)
        per = 5 * FRAME
        self.wait(round(h.heard[0][0] + 11 * per + 201 * 1152 / 44.1 * 1.5 - ms - self.now))
        return h

    def test_the_last_second_of_a_song(self):
        """The next one is on its way already, but whoever looks or taps means the one they hear."""
        self.last_second('nothing', 'pause', 'quality')

    def test_other_songs_in_the_last_second_of_one(self):
        self.last_second('next', 'button', 'previous')

    def test_jumps_in_the_last_second_of_a_song(self):
        self.last_second('-10', '+10')

    def test_the_end_of_the_music_in_the_last_second_of_a_song(self):
        self.last_second('stop', 'delete')

    def last_second(self, *each):
        whole = 8040
        for ms in (900, 400):
            for what in each:
                self.setUp()
                h = self.near_the_end(ms)
                song, at = self.hears(h)
                self.assertEqual(song, 1)
                self.assertLess(at, whole)
                page, second = self.song_and_second()
                self.assertEqual(page, 1, f'{ms} ms before its end the page shows another song')
                self.assertTrue(self.says('Playing'), self.show())
                self.assertLess(abs(at / 1000 - second), 1.1)
                why = f'{what} {ms} ms before the end'
                if what == 'pause':
                    self.play_pause()
                    self.wait(1500)
                    self.assertEqual(self.song_and_second()[0], 1)
                    self.assertTrue(self.says('Paused'), self.show())
                    self.play_pause()
                if what == 'next':
                    self.press('/next.bin')
                if what == 'button':
                    self.hide_app()
                    self.button(0x4B)
                if what == 'previous':
                    self.press('/previous.bin')
                if what in ('-10', '+10'):
                    self.go(TIME)
                    self.press(what)
                if what == 'stop':
                    self.go(TIME)
                    self.press('Stop')
                if what == 'quality':
                    self.go(SOUND)
                    self.press('Quality')
                if what == 'delete':
                    self.go(SONG)
                    self.press('Delete song')
                    self.press('Tap again')
                self.wait(3000)
                self.shown or self.show_app()
                runs = self.runs(h)
                a, b = (runs[-2:] if len(runs) > 1 else (runs[0], None))
                told = f'{why}: {self.in_words(h)}'
                if what == 'stop':
                    self.assertIsNone(b, told)
                    self.assertEqual(self.song_and_second(), (1, 0))
                    self.assertFalse(self.says('Playing'))
                    self.finish()
                    continue
                if what in ('previous', '-10'):
                    self.assertEqual((b[2], b[3]), (1, 0), told)
                    self.assertLess(b[0] - a[1], 900, told)
                elif what == 'pause':
                    rest = runs[1]
                    self.assertEqual(rest[2], 1, told)
                    self.assertLess(
                        abs(rest[3] - a[4]) if len(runs) == 2 else abs(rest[3] - runs[0][4]), 60, told
                    )
                    self.assertGreater(rest[4], whole - 60, told)
                    self.assertEqual(self.names()[-1], 2, told)
                else:
                    after = next(r for r in runs if r[2] == 2)
                    self.assertEqual(after[3], 0, told)
                    before = [r for r in runs if r[2] == 1][-1]
                    if what in ('nothing', 'quality'):
                        self.assertGreater(before[4], whole - 30, told)
                        self.assertLess(after[0] - before[1], 30, told)
                    else:
                        self.assertLess(after[0] - before[1], 900, told)
                    self.assertNotIn(3, self.names(), told)
                if what == 'delete':
                    self.assertNotIn(f'{MARKET}/730418301/s001.bin', self.files)
                else:
                    song, at = self.hears(h)
                    page, second = self.song_and_second()
                    self.assertEqual(page, song, told)
                    self.assertLess(abs(at / 1000 - second), 1.3, told)
                self.finish()

    def test_the_last_second_of_the_last_song(self):
        """The page and the headphones are told that the music has ended when it has. A tap before that is a
        pause, not a new beginning.
        """
        for how in ('page', 'button', 'nothing'):
            self.setUp()
            h = self.near_the_end(500, songs=1)
            self.assertEqual(self.song_and_second()[0], 1)
            self.assertTrue(self.says('Playing'), self.show())
            at = self.hears(h)[1]
            if how == 'nothing':
                self.wait(700)
                self.go(PLAYER)
                self.assertFalse(self.says('Playing'), self.show())
                self.assertGreater(self.runs(h)[-1][4], 8000)
                self.finish()
                continue
            self.play_pause() if how == 'page' else self.button(0x46)
            self.wait(1200)
            self.go(PLAYER)
            self.assertTrue(self.says('Paused'), self.show())
            self.assertEqual(len(self.runs(h)), 1)
            self.play_pause()
            self.wait(3000)
            first, rest = self.runs(h)
            self.assertLess(abs(rest[3] - first[4]), 60)
            self.assertLess(abs(rest[3] - at), 60)
            self.assertGreater(rest[4], 8000)
            self.assertEqual(self.names(), [1, 1])
            self.finish()

    def test_a_stream_that_the_headphones_end_in_the_last_second(self):
        """They believe what they were told last. "Playing" would make the first press of their button a
        pause.
        """
        for ms in (900, 300):
            self.setUp()
            h = self.near_the_end(3000, songs=1)
            told, usual = [], h.control_reply
            watch = lambda: self.control(
                bytes([0x50, 0x11, 0x0E, 3, 0x48, 0, 0, 0x19, 0x58, 0x31, 0, 0, 5, 1, 0, 0, 0, 0])
            )

            def reply(d):
                if d[0] & 2 and d[9:10] == b'\x31' and d[13] == 1:
                    told.append(d[14])
                    d[3] == 13 and self.at(5, watch)
                return usual(d)

            h.control_reply = reply
            watch()
            self.wait(3000 - ms)
            self.assertEqual(told[-1], 1)
            self.assertGreater(self.now - h.media[-1][0], 100)
            h.hung_up()
            self.headphones_say(h, bytes([0x50, 8, 4]))
            self.wait(3000)
            self.assertNotEqual(told[-1], 1, ms)
            self.go(PLAYER)
            self.assertFalse(self.says('Playing'), self.show())
            self.finish()

    def test_new_starts_lose_nothing(self):
        """A pause throws away what the headphones hold, and they may still have half a second. The song goes
        on where the listener was.
        """
        self.new_starts(('band', 720), ('band', 950), ('band', 1300), ('headphones', 0))

    def test_new_starts_after_the_radio_was_gone_lose_nothing(self):
        self.new_starts(('radio', 720), ('radio', 950), ('radio', 1300))

    def new_starts(self, *each):
        for what, ms in each:
            self.setUp()
            h = self.playing()
            starts = self.starts(h)
            if what == 'band':
                self.block(ms)
            if what == 'radio':
                self.hole(ms)
            if what == 'headphones':
                h.stream = 'open'
                h.turns.append(('pause', self.now, len(h.heard)))
                self.headphones_say(h, bytes([0x30, 9, 4]))
            self.wait(ms + 3000)
            (silence, step), = self.breaks(h)
            self.assertTrue(-60 < step < (200 if ms > 1000 else 60), (what, ms, step))
            self.assertLess(silence, max(0, ms - 1100) + 750, (what, ms))
            self.assertEqual(self.starts(h) - starts, 1)
            self.assertEqual(self.page_number('Restarts'), what != 'headphones')
            self.finish()

    def test_a_radio_that_is_a_little_too_slow(self):
        """Packets of the best quality take longer to send than they sound, all the time. The next quality
        fits. If the reserve was full before, nobody hears anything of it.
        """
        slow = lambda data: round(len(data) / 603 * 17)
        h = self.playing()
        self.air_ms = slow
        self.wait(20000)
        self.assertEqual((self.quality(h), [b for b in self.breaks(h) if b[0]]), (39, []))
        self.finish()
        self.setUp()
        self.air_ms = slow
        h = self.playing(wait=20000)
        self.assertEqual(self.quality(h), 39)
        bad = [r for r, b in zip(self.runs(h)[1:], self.breaks(h)) if b[0]]
        self.assertLess(bad[-1][0] - bad[0][0], 2500)
        self.assertLess(bad[-1][0], self.now - 15000)
        self.finish()

    def test_headphones_that_take_less_than_the_reserve(self):
        """Nobody knows how much AirPods take. The player keeps what they take, and takes that for no fault of
        the radio.
        """
        for room in (250, 450, 700):
            self.setUp()
            self.takes = room
            h = self.playing(wait=15000)
            self.assertEqual((self.quality(h), self.breaks(h), self.starts(h)), (53, [], 1), room)
            ready = self.page_number('Kept ready / least')
            self.assertTrue(room - 230 < ready < room + 30, (room, ready))
            self.assertEqual([self.page_number(n) for n in ('Gaps', 'Longest delay', 'Restarts')], [0, 0, 0])
            song, at = self.hears(h)
            page, second = self.song_and_second()
            self.assertLess(abs(at / 1000 - second), 1.1)
            self.play_pause()
            self.wait(1500)
            self.assertEqual(h.stream, 'open')
            self.play_pause()
            self.wait(4000)
            (_, step), = self.breaks(h)
            self.assertTrue(-260 < step < 60, (room, step))
            self.go(PLAYER)
            self.press('/next.bin')
            tapped = self.now
            self.wait(3000)
            after = self.runs(h)[-1]
            self.assertEqual((after[2], after[3]), (2, 0))
            self.assertLess(after[0] - tapped, 1000)
            self.block(room - 100)
            self.wait(3000)
            self.assertEqual((self.quality(h), len(self.breaks(h))), (53, 2), room)
            self.finish()

    def test_a_chip_whose_count_cannot_be_read(self):
        """The page says so, and the headphones are still woken."""
        self.uncounted((600, 600, 500, 1), (600, 300, 800, 1), (400, 400, 700, 1), (250, 200, 880, 1))

    def test_a_chip_whose_count_cannot_be_read_and_other_pauses(self):
        self.uncounted((800, 700, 400, 1), (300, 300, 850, 1), (0, 0, 850, 1), (0, 0, 400, 0), (450, 0, 0, 0))

    def uncounted(self, *each):
        for still, since, gone, anew in each:
            self.counted = False
            self.setUp()
            h = self.playing()
            starts = self.starts(h)
            still and self.block(still)
            gone and self.at(since, lambda: self.hole(gone))
            self.wait(max(still, since + gone) + 1500)
            self.plays(h, f'stands still {still} ms, radio gone {gone} ms from {since} on', 2000)
            self.assertEqual(self.starts(h) - starts, anew, (still, since, gone))
            self.go(INFO)
            t = self.texts()
            self.assertEqual(t[t.index('Radio pause') + 1], '--')
            self.finish()


class AsItComes(Air):
    """0 s, and AirPods that break down when they hold more than 300 ms. 240 lie in them after a START, and
    nothing may ever add to that.
    """
    kept = 0

    def test_short_pauses_of_the_band(self):
        [self.one_pause('band', ms) for ms in (100, 200, 260, 330, 400, 460)]

    def test_long_pauses_of_the_band(self):
        [self.one_pause('band', ms) for ms in (540, 620, 700, 1000, 2600)]

    def test_short_pauses_of_the_radio(self):
        [self.one_pause('radio', ms) for ms in (100, 200, 260, 330, 400, 460)]

    def test_long_pauses_of_the_radio(self):
        [self.one_pause('radio', ms) for ms in (540, 620, 700, 1000, 2600)]

    def one_pause(self, what, ms):
        self.setUp()  # what was stuck in the radio is heard before the new start
        h = self.playing(wait=2500)
        starts = self.starts(h)
        self.assertLess(h.most, 255)
        self.block(ms) if what == 'band' else self.hole(ms)
        self.wait(ms + 1500)
        why = f'{what} {ms} ms: {h.most:.0f} ms at most, {self.breaks(h)}'
        self.assertLess(h.most, 262, why)
        self.assertFalse(h.broke)
        self.plays(h, why, 2000)
        found = self.breaks(h)
        self.assertLess(len(found), 3 if ms >= 650 else 2, why)
        if ms <= 200:
            self.assertEqual(found, [], why)
        if found:
            self.assertTrue(-60 < found[0][1] < 200, why)
            self.assertLess(found[0][0], ms + 450, why)
        self.assertEqual(self.starts(h) - starts, 0 if ms < (480 if what == 'band' else 650) else 1, why)
        # 80 ms are kept ready, and the chip takes another 170 before it is full
        self.assertAlmostEqual(
            self.page_number('Longest delay'),
            max(0, ms - (86 if what == 'band' else 256)),
            delta=25,
            msg=f'the page after {why}'
        )
        self.finish()

    def test_pauses_that_follow_each_other(self):
        """What is missing after one must not be sent on top after the next."""
        for what in ('band', 'radio', 'both'):
            self.setUp()
            h = self.playing(wait=2500)
            for n in range(12):
                ms = (330, 120, 420, 250)[n % 4]
                (self.block if what == 'band' or what == 'both' and n % 2 else self.hole)(ms)
                self.wait(ms + 40 + 90 * (n % 5))
            self.assertLess(h.most, 262, what)
            self.assertFalse(h.broke)
            self.wait(1500)
            self.plays(h, what, 2000)
            self.finish()

    def test_a_hang_right_after_the_last_packet_of_a_song(self):
        """Nothing of the song is lost, and nothing comes twice."""
        h = self.session(songs=1, seconds=3)
        self.play_pause()
        self.wait(6000)
        whole = len(h.media)
        self.finish()
        for songs in (1, 2):
            for early in (0, 1, 3):
                self.setUp()
                h = self.session(songs=songs, seconds=3)
                self.play_pause()
                self.until(lambda: len(h.media) >= whole - early, 9000, 'the end of the song')
                self.block(700)
                self.wait(2500)
                self.assertEqual({step or 0 for _, step in self.breaks(h)} | {0}, {0}, self.in_words(h))
                self.assertAlmostEqual(max(r[4] for r in self.runs(h) if r[2] == 1), 3030, delta=3)
                self.assertEqual(self.names(), [1, 2][:songs])
                self.finish()

    def test_a_skip_follows_at_once(self):
        """There is so little in them that the new song simply comes next, without the half second of a pause.
        """
        h = self.playing(songs=3)
        tapped = self.now
        self.press('/next.bin')
        self.wait(1500)
        old, new = self.runs(h)
        self.assertEqual((new[2], new[3]), (2, 0))
        self.assertLess(new[0] - tapped, 350)
        self.assertLess(new[0] - old[1], 30)
        self.assertEqual(self.starts(h), 1)
        self.assertLess(h.most, 255)
        self.finish()

    def test_a_change_of_songs_and_of_the_quality(self):
        h = self.session(songs=3, seconds=8)
        self.play_pause()
        self.wait(3000)
        self.go(SOUND)
        self.press('Quality')
        self.wait(20500)
        self.assertEqual(
            [(silence, step) for silence, step in self.breaks(h) if step is None], [(0, None)] * 2
        )
        self.assertTrue(
            all(silence < 30 and (step is None or 0 <= step < 30) for silence, step in self.breaks(h)),
            self.breaks(h)
        )
        self.assertLess(h.most, 262)
        self.assertEqual(self.starts(h), 1)
        self.finish()

    def test_a_radio_that_is_a_little_too_slow(self):
        """It lowers the quality soon, and then nothing is missing any more."""
        slow = lambda data: round(len(data) / 603 * 17)
        h = self.playing(wait=3000)
        self.air_ms = slow
        self.wait(16000)
        self.assertEqual(self.quality(h), 39)
        bad = [r for r, b in zip(self.runs(h)[1:], self.breaks(h)) if b[0]]
        self.assertLess(bad[-1][0] - bad[0][0], 3500)
        self.assertLess(bad[-1][0], self.now - 9000)
        self.assertFalse(h.broke)
        self.finish()

    def test_a_radio_with_little_hiccups_keeps_the_quality(self):
        """60 ms every half second are nothing unusual."""
        h = self.playing(wait=3000)
        for _ in range(40):
            self.hole(60)
            self.wait(500)
        self.assertEqual((self.quality(h), self.breaks(h), self.starts(h)), (53, [], 1))
        self.finish()

    def test_it_sends_what_version_0_2_3_sent(self):
        """That one played for hours on real AirPods Pro 2, with joint stereo as well. The time of every
        packet after Play, its length and its head, up to a pause.
        """
        import hashlib
        Hard.setUpClass()
        for joint, known in ((False, SENT_BY_0_2_3[0]), (True, SENT_BY_0_2_3[1])):
            t = Hard('known')
            t.setUp()
            sent = []
            real = t.packet_out

            def packet_out(buf, t=t, sent=sent, real=real):
                total, offset, cid = struct.unpack('<HHH', t.rd(buf, 6))
                sent.append((round(t.now), total - offset, bytes(t.rd(buf + 4 + offset, 13))))
                real(buf)

            t.packet_out = packet_out
            t.leave_out_the_sound()
            t.tones(3, 8)
            h = Headphones()
            h.clock = lambda: t.now
            t.found = [(AIRPODS, h)]
            t.start_app()
            if joint:
                t.go(SOUND)
                t.press('Joint stereo')
            t.go(BLUETOOTH)
            t.press('Search')
            t.until(lambda: t.says('AirPods Pro'), 5000, 'the headphones')
            t.press('AirPods Pro')
            t.until(lambda: t.says('Connected'), 15000, 'the connection')
            t.go(PLAYER)
            t.wait(1000)
            sent.clear()
            begun = t.now
            t.play_pause()
            t.wait(20000)
            t.go(PLAYER)
            t.press('/next.bin')
            t.wait(1500)
            found = hashlib.sha256(
                repr([(a - begun, n, d) for a, n, d in sent if n > 200]).encode()
            ).hexdigest()[:16]
            self.assertEqual((len(h.heard), found), known, 'joint' if joint else 'separate')


SENT_BY_0_2_3 = (1497, 'a942d53c7540c3a9'), (1497, '0c590a24fe80387d')  # separate, joint


class Listener(Air):
    """Random changes of the quality and the reserve, pauses, and whatever keeps the music up. What is heard
    must fit to it, and to the page. The headphones of even numbers are AirPods that break down when they
    hold too much, so there the reserve stays off.
    """

    def session_with(self, seed, steps=16):
        r = random.Random(seed)
        self.kept = 2 * (seed % 2)
        self.story = []
        length = r.choice((3, 8, 30))
        h = self.session(songs=5, seconds=length)
        kinds = dict(quality=5, pause=6, reserve=2 if self.kept else 0, hole=4, block=4, storage=4, wait=4)
        say = lambda what, note=None: self.story.append((round(self.now), what, note))
        self.play_pause()
        self.wait(r.choice((1500, 4500)))
        for _ in range(steps):
            what = r.choices(list(kinds), kinds.values())[0]
            self.go(PLAYER)
            if what == 'quality':
                say(what)
                self.go(SOUND)
                self.press('Quality')
            if what == 'reserve':
                say(what)
                self.go(SOUND)
                self.press('Kept ready')
            if what == 'hole':
                ms = r.choice((150, 400, 650, 1200, 2500))
                say(what, ms)
                self.hole(ms)
            if what == 'block':
                ms = r.choice((60, 150, 400, 650, 1200))
                say(what, ms)
                self.block(ms)
            if what == 'storage':
                ms = r.choice((50, 200, 600, 1000))
                say(what, ms)
                self.storage_busy(ms)
            if what == 'pause':
                # after the last song
                if not self.says('Playing'):
                    break
                say(what)
                self.play_pause()
                self.wait(r.choice((0, 30, 120, 330, 1000, 2500)))
                self.go(PLAYER)
                say('play')
                self.says('Paused') and self.play_pause()
            self.wait(r.choice((0, 0, 50, 200, 700, 1500, 3500)))
        self.wait(5000)
        self.go(PLAYER)
        self.assertFalse(h.asleep and h.stream == 'playing', 'asleep')
        self.assertFalse(h.broke, f'they got {h.most:.0f} ms at once: {self.story}')
        self.kept or self.assertLess(h.most, 275, self.story)
        self.compare(h, length)
        self.finish()

    def compare(self, h, length):
        """All songs lie behind each other on one line, so every step on it can be told: 0 if nothing is lost
        and nothing comes twice.
        """
        runs = self.runs(h)
        begins = [0, 0]
        [
            begins.append(begins[-1] + len(self.files[f'{MARKET}/730418301/s{n:03}.bin']) / 40)
            for n in range(1, 6)
        ]
        for a, b in zip(runs, runs[1:]):
            near = [x for x in self.story if a[1] - 4500 < x[0] <= b[0]]
            kinds = {x[1] for x in near}
            paused, stuck = 'pause' in kinds, bool(kinds & {'hole', 'block'})
            why = f'{self.in_words(h)} | {near}'
            # A pause does not reach headphones without a radio: they play on for up to a second. After a hole
            # that was heard the player knows the place to 0.1 s. Whatever comes while they sleep is lost:
            # after a long hole that is up to 28 packets. A new start goes back to what they threw away, but
            # not if the storage is busy just then. Another quality changes nothing. After a pause in the last
            # 0.1 s of a song the next one begins: the decoder cannot start with so little.
            step = begins[b[2]] + b[3] - begins[a[2]] - a[4]
            low = -1500 if paused and stuck else -120 if stuck else -60
            high = 700 if stuck and 'storage' in kinds else 450 if stuck else 120 if paused else 60
            self.assertTrue(low <= step <= high, f'{step:.0f} ms at {b[0]:.0f}, not {low} to {high}: {why}')
            if not paused and not stuck:
                self.assertLess(b[0] - a[1], 30, f'silence: {why}')
        if self.says('Playing'):
            song, at = self.hears(h)
            page, second = self.song_and_second()
            self.assertEqual(page, song, f'the page is at another song: {self.in_words(h)}')
            self.assertTrue(
                -1.3 < second - at / 1000 < .4,
                f'the page says {second} s, heard {at / 1000:.1f} s: {self.in_words(h)}'
            )

    story = ()


def sessions(first, count):
    """Runs random sessions in this process; prints one line for each."""
    Listener.setUpClass()
    bad = 0
    for seed in range(first, first + count):
        t = Listener()
        t.setUp()
        start = time.monotonic()
        try:
            t.session_with(seed)
            print(f'ok   random session {seed} ({time.monotonic() - start:.0f} s)', flush=True)
        except Exception as e:
            bad += 1
            print(
                f'FAIL random session {seed}: {type(e).__name__} {str(e).splitlines()[0][:900] if str(e) else ""}',
                flush=True
            )
        if sys.argv[1:2] == ['--seed']:
            print('\n'.join(map(str, t.story)))
    return bad


def load_tests(loader, tests, pattern):
    return unittest.TestSuite(
        kind(n) for kind in (Air, AsItComes) for n in sorted(vars(kind)) if n.startswith('test_')
    )


if __name__ == '__main__':
    if sys.argv[1:2] == ['--seed']:
        sys.exit(sessions(int(sys.argv[2]), 1))
    if sys.argv[1:2] == ['--sessions']:
        sys.exit(sessions(int(sys.argv[2]), int(sys.argv[3])))
    if len(sys.argv) > 1 and not sys.argv[1].isdigit():
        unittest.main()
    from concurrent.futures import ThreadPoolExecutor
    for hertz in (300, 400, 500, 600, 700):
        for seconds in (3, 8, 30):
            tone(hertz, seconds)
    wanted = int(sys.argv[1]) if len(sys.argv) > 1 else 32
    each = 8
    jobs = [
        [f'{kind.__name__}.{n}']
        for kind in (Air, AsItComes)
        for n in sorted(vars(kind))
        if n.startswith('test_')
    ] + [['--sessions', str(s), str(min(each, wanted + 1 - s))] for s in range(1, wanted + 1, each)]

    def run(job):
        t = time.monotonic()
        r = subprocess.run([sys.executable, __file__, *job], capture_output=True, text=True)
        return job, r, time.monotonic() - t

    bad = False
    with ThreadPoolExecutor(
        int(os.environ.get('BENCH_JOBS') or max(2, (os.cpu_count() or 2) * 9 // 16))
    ) as pool:
        for job, r, t in pool.map(run, jobs):
            bad |= r.returncode != 0
            if job[0] == '--sessions':
                print(r.stdout, end='')
                r.stderr and r.returncode and print(r.stderr[-1500:])
            else:
                print(
                    f'{"ok  " if r.returncode == 0 else "FAIL"} {job[0].split(".test_")[1].replace("_", " ")}{", as it comes" if job[0][:2] == "As" else ""} ({t:.0f} s)'
                )
                r.returncode and print(r.stderr[-2500:])
    sys.exit(bad)
