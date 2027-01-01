#!/usr/bin/env python3
"""The player against difficult headphones and a busy band.

Every scenario here was a real fault once, found by a reviewer who had not written the code. The random sessions mix
all of it: refused and late answers, dropped streams, read errors, damaged songs, a page that holds the core for long,
packs that come and go, and Bluetooth going off and on. Afterwards the player must still connect, play and pause. In
the storms the band and the radio hang while somebody taps; there the page, the music and the files must agree.

usage: band10_player_hard.py [RANDOM SESSIONS]   default 48; environment as for band10_player_bench.py
       band10_player_hard.py --seed N            one session with everything that happened in it
       band10_player_hard.py --storm N           the same for a storm; half as many of them run as sessions
"""
import os, random, struct, subprocess, sys, time, unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from band10_player_bench import *

AIRPODS_CARD = 'AirPods Pro'
SDP_COMMIT, SDP_UNREGISTER = 0x0C3CB078, 0x0C3CB190
OURS = ['350319110a', '350919110e19110f19110c']  # what the player announces: it sends music, and has a remote control


class Hard(PlayerMachine):
    fail_read = on_read = None
    refuse = None
    broke = refused = slow_write = 0
    cancels = None
    control, button = Player.control, Player.button

    # --- a band with problems
    def malloc(self):
        if self.refuse and self.refuse(self.r(0)):
            self.refused += 1
            return 0
        return super().malloc()

    def f_read(self):
        name, at = self.fds[self.r(0)][:2]
        if name not in self.files:
            return -5 & 0xFFFFFFFF
        if self.fail_read and self.fail_read(name, at):
            self.broke += 1
            return -5 & 0xFFFFFFFF
        fd, count = self.r(0), super().f_read()
        self.on_read and self.on_read(fd, count)
        return count

    def f_write(self):
        if self.slow_write and self.rd(self.lock(), 1)[0]:
            self.at(0, lambda: self.hold(self.slow_write))
        return super().f_write()

    # Bluetooth goes off and on. The firmware's own code (0x0c3b3068) ends the owner: it frees the arguments
    # of its timers and calls nobody.
    def real_owner(self):
        self.cancels = {}
        self.w(OWNER, self.alloc(b'\0' * 12))

        def external():
            self.cancels[self.r(1), self.r(3)] = self.r(2)
            self.work.append((self.r(1), self.r(0), self.w(self.sp()) & 255, self.r(3)))
            return 0

        self.hook(EXTERNAL, external)

    def free(self):
        p = self.r(0)
        self.assertFalse(
            p and p not in self.blocks and getattr(self, 'ending', False),
            f'the firmware frees {p:#x}, which is no memory block'
        )
        return super().free()

    def switch_off(self):
        # it is this task that switches it off
        if self.frozen:
            self.wait(self.frozen_until - self.now)
        # 0x0c3c7584: every link is closed first
        for c in sorted((c for c, v in self.channels.items() if v[3]), reverse=True):
            self.closed(c, 0x16)
        owner = self.w(OWNER)
        self.ending = True
        self.as_owner(0x0C3B3068, owner)
        self.ending = False
        for run, who, event, arg in self.work:
            # 0x0c4d20ac
            if who == owner and self.cancels.get((run, arg)):
                self.as_owner(self.cancels[run, arg] & ~1, 0, event, arg)
        self.work = [x for x in self.work if x[1] != owner]
        self.w(OWNER, 0)
        self.power = 0
        self.tell(0, 0)

    # its owner is a new task
    def switch_on(self):
        self.w(OWNER, self.alloc(b'\0' * 12))
        self.priority = 103
        self.uc.mem_write(OWNER_TASK + 0x10, bytes([103, 103]))
        self.power = 4
        self.tell(0, 4)

    def announced(self, service=1):
        """The lists of services in the band's own service records."""
        out = []
        for record in self.walk(self.w(self.w(0x200B7890)) + 8, 4):
            for n in self.walk(record, 4):
                number, length = struct.unpack('<HH', self.rd(n, 4))
                number == service and out.append(self.rd(n + 4, length).hex())
        return sorted(out)

    def records_are_gone(self):
        """The firmware frees them all when it takes its whole Bluetooth down (0x0c3cdd88)."""
        for handle in self.announced(0):
            self.raw(SDP_UNREGISTER, int(handle[2:], 16))
        self.assertEqual(self.announced(), [])

    def battery_saver(self, same, ms=20000):
        """The band's own battery saver. Bluetooth goes off, and the band's program deletes its client and with it everybody's
        registration. When the wearer leaves it, the program makes a new client (0x0c53c2a4), often where the old one was. The
        service records stay all the while.
        """
        self.switch_off()
        self.wait(20)
        self.w(CLIENT, 0)
        self.w(HANDLE, 0)
        del self.registry[:]
        self.wait(ms)
        self.uc.mem_write(0x200D2000, b'\0' * 0x80)
        client = self.client()
        if not same:
            self.uc.mem_write(client + 0x100, bytes(self.rd(client, 0x80)))
            self.uc.mem_write(client, b'\xdd' * 0x80)
            client += 0x100
            self.w(CLIENT, client)
        self.stock = self.raw(REGISTER, client, STOCK_TABLE)
        self.w(HANDLE, self.stock)
        self.switch_on()

    def alive(self, at):
        return self.channels[struct.unpack('<H', self.rd(at, 2))[0]][3]

    def packet_out(self, buf):  # the firmware throws a packet for a dead channel away (0x0c3c4206)
        if self.cancels is not None and not self.alive(buf + 4):
            self.give(buf)
            return
        super().packet_out(buf)

    def hang_up(self, req):  # and answers nothing when asked to close one
        if self.cancels is not None and not self.alive(req):
            self.give(req)
            return
        super().hang_up(req)

    # --- shortcuts
    def leave_out_the_sound(self):
        """Silence in, a frame of the right length out: much quicker, for whatever is not about the sound
        itself.
        """
        for part in ('9mp3d_synth', '18mp3d_synth_granule', '10L3_imdct36'):
            self.hook(
                next(
                    v & ~1 for k,
                    v in self.symbols.items() if k.endswith(part) or part[2:] == k[-len(part) + 2:]
                ),
                lambda: 0
            )
        self.hook(self.symbols['canopus_sbc_encoder_encode'] & ~1, self.encode)

    def encode(self):
        return self.w(self.sp())

    def known(self):
        t = Hard('known')
        t.setUp()
        t.session(songs=1)
        t.wait(1500)
        return t.files[PEER]

    def again(self, h=None, songs=3, seconds=30):
        """The band after a restart, with headphones it knows."""
        peer = self.known()
        h = h or Headphones(paired=True)
        self.tones(songs, seconds)
        self.files[PEER] = peer
        self.found = [(AIRPODS, h)]
        return h

    def plays(self, h, what, ms=3000):
        n, m = len(h.heard), len(h.media)
        self.wait(ms)
        self.assertGreater(
            len(h.heard) - n,
            100,
            f'{what}: heard {len(h.heard) - n} of {len(h.media) - m} packets, sink {h.stream}, {self.now_page()}'
        )

    def quiet(self, h, what, ms=3000):
        n = len(h.media)
        self.wait(ms)
        self.assertLess(len(h.media) - n, 5, f'{what}: {self.now_page()}')

    def now_page(self):
        p = self.page
        self.go(PLAYER)
        s = self.show()
        self.page = p
        return s

    def leave(self):
        for c in sorted((c for c, v in self.channels.items() if v[3]), reverse=True):
            self.closed(c, 8)

    def slow_dial(self, ms):
        keep = self.dial
        self.dial = lambda req: self.at(ms, lambda: keep(req))
        return keep

    def first_answer(self, h, signal, change):
        """Changes how the headphones answer this signal the first time."""
        usual, left = h.reply, [1]

        def reply(d):
            if d[0] & 3 == 0 and d[1] & 63 == signal and left:
                left.pop()
                return change(d, usual)
            return usual(d)

        h.reply = reply

    def test_headphones_busy_with_the_phone(self):
        h = self.again()
        usual = h.reply
        h.busy = True
        h.reply = lambda d: bytes(
            [d[0] & 0xF0 | 2, 1, 0x0A, 8]
        ) if h.busy and d[0] & 3 == 0 and d[1] & 63 == 1 else usual(d)
        self.start_app()
        self.play_pause()
        self.wait(4000)
        self.assertEqual(h.heard, [])
        h.busy = False
        self.play_pause()
        self.plays(h, 'after the phone let go of them', 6000)
        self.finish()

    def test_other_headphones_after_unfit_ones(self):
        self.tones(seconds=30)
        a, b = Headphones(caps=(0x12, 0x15, 2, 35)), Headphones()
        self.found = [(bytes.fromhex('AABBCCDDEEFF'), a)]
        self.start_app()
        self.go(BLUETOOTH)
        self.press('Search')
        self.until(lambda: self.says(AIRPODS_CARD), 5000)
        self.press(AIRPODS_CARD)
        self.wait(5000)
        self.assertFalse(self.says('Connected'), self.show())
        self.found = [(AIRPODS, b)]
        if self.says('Stop search'):
            self.press('Stop search')
            self.wait(1000)
        self.press('Search')
        self.wait(4000)
        self.draw()
        cards = [i[2] for i in self.items if i[0] == 'box' and i[2] and i[2] >> 24 == 0x13]
        for card in cards:
            self.go(BLUETOOTH)
            self.tap(card)
            self.wait(6000)
            self.draw()
            if self.says('Connected'):
                break
        self.assertTrue(self.says('Connected'), self.show())
        self.play_pause()
        self.plays(b, 'the other headphones')
        self.finish()

    def test_nonsense_from_the_headphones_in_a_song(self):
        h = self.session(seconds=30)
        self.play_pause()
        self.until_heard(h)
        self.headphones_say(h, bytes([0x54, 7]))
        self.wait(3000)
        self.go(BLUETOOTH)
        if not self.says('Connected'):
            self.press('Reconnect')
            self.until(lambda: self.says('Connected'), 15000, 'a new connection')
        self.go(PLAYER)
        self.says('Playing') or self.play_pause()
        self.plays(h, 'afterwards')
        self.finish()

    def test_the_page_holds_the_core_for_long(self):
        h = self.session(seconds=30)
        self.play_pause()
        self.until_heard(h, 100)
        for _ in range(12):
            self.hold(60)
            self.wait(130)
        self.wait(600)
        self.assertTrue(self.says('Playing'), self.show())
        self.plays(h, 'after the page was slow')
        self.finish()

    def test_a_volume_change_does_not_stop_the_music(self):
        """The page writes a small file while it holds the core; on a real band that takes a while."""
        h = self.session(seconds=30)
        self.play_pause()
        self.until_heard(h, 100)
        self.slow_write = 80
        self.go(SOUND)
        for _ in range(4):
            self.tap(
                next(i[2] for i in self.items if i[0] == 'box' and i[2] and i[1][0] > 100 and i[1][1] < 200)
            )
            self.wait(400)
        self.go(PLAYER)
        self.assertTrue(self.says('Playing'), self.show())
        self.plays(h, 'after the volume was changed')
        self.finish()

    def radio_stops(self, ms):
        quick = self.flow_delay
        self.flow_delay = ms
        self.wait(ms)
        self.flow_delay = quick
        self.wait(2000)

    def number(self, name):
        self.go(INFO)
        t = self.texts()
        return int(t[t.index(name) + 1].split()[0])

    def test_interruptions_of_the_radio(self):
        """Short ones are not heard, and with a second of music in the headphones none up to 0.6 s. After a
        long one they hold as much as before it, and the page has counted it.
        """
        h = self.session(songs=2, seconds=30)
        self.play_pause()
        self.wait(3000)
        full = self.listen(h)[1]
        self.assertGreater(full, 200)
        self.radio_stops(200)
        self.assertEqual((self.listen(h)[0], self.number('Gaps')), ([], 0))
        self.radio_stops(900)
        holes, store = self.listen(h)
        self.assertTrue(holes)
        self.assertGreater(store, full - 40)
        self.assertGreaterEqual(self.number('Gaps'), 1)
        before = len(holes)
        self.radio_stops(180)
        self.assertEqual(len(self.listen(h)[0]), before, 'a short interruption after a long one is heard')
        self.assertEqual(frames(h)[-1][2], 53)
        self.assertFalse(h.broke)
        self.finish()

    def test_interruptions_of_the_radio_with_a_second_ready(self):
        self.kept = 2
        h = self.session(songs=2, seconds=30)
        self.play_pause()
        self.wait(4000)
        full = self.listen(h)[1]
        self.assertGreater(full, 1100)
        for ms in (250, 560):
            self.radio_stops(ms)
            self.assertEqual((self.listen(h)[0], self.number('Gaps'), self.number('Restarts')), ([], 0, 0))
            self.wait(1000)
            self.assertGreater(self.listen(h)[1], full - 20)
        self.radio_stops(1700)
        self.assertEqual(self.number('Restarts'), 1)
        counted = self.number('Gaps')
        self.assertGreaterEqual(counted, 1)
        self.assertGreater(self.number('Longest delay'), 300)
        self.wait(2500)
        self.assertGreater(self.listen(h)[1], full - 20)
        before = self.listen(h)[0]
        self.radio_stops(560)
        self.assertEqual(self.listen(h)[0], before, 'an interruption after a long one is heard')
        self.assertEqual(frames(h)[-1][2], 53)
        self.go(PLAYER)
        self.press('/next.bin')
        self.until_heard(h)
        self.assertEqual(self.number('Gaps'), counted, 'the count is gone with the next song')
        self.go(BLUETOOTH)
        self.press('Disconnect')
        self.wait(3000)
        self.go(PLAYER)
        self.play_pause()
        self.until_heard(h, ms=20000)
        self.assertEqual((self.number('Gaps'), self.number('Longest delay')), (0, 0))
        self.finish()

    def test_a_read_error_in_the_last_song(self):
        h = self.session(songs=1, seconds=30)
        self.play_pause()
        self.until_heard(h)
        self.fail_read = lambda name, at: '/s0' in name
        self.until(lambda: self.broke, 3000, 'the error')
        self.fail_read = None
        self.until(
            lambda: self.says('Paused') or not self.says('Playing'),
            6000,
            'the end of what was read before it'
        )
        self.play_pause()
        self.plays(h, 'Play after a read error')
        self.finish()

    # --- a storage that is blocked, and a Bluetooth task that gets no turn
    def standstill(self, ms):
        self.at(0, lambda: setattr(self, 'now', self.now + ms))

    def starts(self, h):
        return h.signals.count((0, 7))

    def test_the_music_goes_on_while_the_storage_is_busy(self):
        """The screen wakes up, and the band's log service holds the storage for a second. The real band fell
        silent.
        """
        self.leave_out_the_sound()
        h = self.session(songs=3, seconds=8)
        self.play_pause()
        self.wait(2500)
        starts = self.starts(h)
        # at two changes of the song, too
        for n in range(14):
            self.storage_busy(1000)
            self.wait(1450 + 37 * n)
        self.assertEqual(self.listen(h)[0], [], 'holes')
        self.assertEqual([n[-7:-4] for n in self.played], ['001', '002', '003'])
        self.assertEqual(self.starts(h), starts)
        self.setUp()
        self.leave_out_the_sound()
        h = self.session(songs=1, seconds=30)
        self.play_pause()
        self.wait(2000)
        self.storage_busy(1000)
        self.wait(3000)
        self.assertEqual((self.number('Gaps'), self.number('Longest delay')), (0, 0))
        self.assertAlmostEqual(self.number('Storage busy'), 1000, delta=40)
        self.finish()

    def test_the_storage_is_busy_for_very_long(self):
        """More than what lies in memory: a hole, but then the song goes on by itself, from where it stopped.
        """
        self.leave_out_the_sound()
        h = self.session(songs=1, seconds=30)
        self.play_pause()
        self.wait(4000)
        self.storage_busy(6000)
        self.wait(6500)
        self.assertGreater(self.longest_pause(h), 1000, 'four seconds lie in memory and in the headphones')
        self.plays(h, 'once the storage is free', 2000)
        self.assertAlmostEqual(self.number('Storage busy'), 6000, delta=60)
        self.assertEqual(self.number('Gaps'), 1)
        self.wait(24000)
        self.assertAlmostEqual(self.music(h), 30, delta=.3)
        self.finish()

    def music(self, h):
        """Seconds of the song that were sent: everything but the silence that goes ahead of it after each
        START.
        """
        return (len(h.media) - 11 * self.starts(h)) * 5 * 128 / 44100

    def test_headphones_that_fell_silent_are_woken(self):
        """A second without music, and AirPods take every packet but play none. On the real band the listener
        had to press pause and play.
        """
        self.woken(((300, 0), (450, 0), (700, 1), (1080, 1), (2500, 1)))

    def test_headphones_that_fell_silent_with_a_second_ready_are_woken(self):
        self.kept = 2
        self.woken(((300, 0), (450, 0), (550, 0), (1080, 1), (2500, 1)))

    def woken(self, all_):
        self.leave_out_the_sound()
        h = self.session(songs=2, seconds=30)
        self.play_pause()
        self.wait(3000)
        for ms, anew in all_:
            starts = self.starts(h)
            self.standstill(ms)
            self.wait(ms + 800)
            self.plays(h, f'after {ms} ms', 1500)
            self.assertEqual(self.starts(h) - starts, anew, f'new starts after {ms} ms')
            self.assertTrue(self.says('Playing'), self.show())
        self.assertEqual((self.number('Gaps'), self.number('Restarts')), (1, 2) if self.kept else (5, 3))
        self.assertGreater(self.number('Longest delay'), 1400 if self.kept else 2380)
        self.assertFalse(h.broke)
        self.go(PLAYER)
        self.wait(500)
        self.draw()
        shown = next(x for x in self.texts() if x.startswith('0:'))
        self.assertAlmostEqual(int(shown[2:]), self.music(h) - .4, delta=1)
        self.wait(14000)
        self.assertAlmostEqual(self.music(h), 30, delta=3)
        self.finish()

    def test_a_standstill_at_the_change_of_the_song(self):
        """After an hour the real AirPods were silent, but the band played on and had counted nothing: the
        clock starts anew with each song.
        """
        self.standstill_at_the_change((0, 300, 0), (0, 600, 1), (0, 1080, 1), (0, 2500, 1))

    def test_a_standstill_at_the_change_of_the_song_with_a_second_ready(self):
        self.standstill_at_the_change((2, 300, 0), (2, 550, 0), (2, 1080, 1), (2, 2500, 1))

    def standstill_at_the_change(self, *each):
        for self.kept, ms, anew in each:
            self.setUp()
            self.leave_out_the_sound()
            h = self.session(songs=3, seconds=8)

            def stall(name, ms=ms):
                Hard.begins(self, name)
                self.names().count(2) == 1 and '/s002' in name and setattr(self, 'now', self.now + ms)

            self.begins = stall
            self.play_pause()
            self.until(lambda: len(self.played) == 2, 12000, 'the second song')
            starts = self.starts(h)
            self.wait(ms + 1000)
            self.plays(h, f'the second song after {ms} ms', 2000)
            self.assertEqual(self.starts(h) - starts, anew, f'new starts after {ms} ms')
            self.assertEqual(self.number('Restarts'), anew)
            self.until(lambda: self.file_number() == 3, 12000, 'the third song')
            self.wait(500)
            self.plays(h, 'the third song', 2000)
            self.finish()

    def test_bluetooth_off_the_moment_a_search_begins(self):
        """The news that it has begun arrives when Bluetooth is off already. Another search is asked for
        meanwhile.
        """
        for again in (False, True):
            self.setUp()
            h = self.again()
            self.real_owner()
            self.start_app()
            self.wait(1500)
            self.leave()
            self.wait(1500)
            self.go(BLUETOOTH)
            self.press('Search')
            self.wait(5)
            self.switch_off()
            self.wait(200)
            self.draw()
            if again:
                for _ in range(2):
                    self.tap(next(i[2] for i in self.items if i[2] and i[2] >> 24 in (14, 15)))
                    self.wait(300)
            self.switch_on()
            self.wait(3000)
            self.draw()
            self.says('Stop search') and self.press('Stop search')
            self.wait(1500)
            self.draw()
            self.press('Reconnect')
            self.until(lambda: self.says('Connected'), 15000, 'the connection')
            self.go(PLAYER)
            self.play_pause()
            self.plays(h, 'after all that', 4000)

    def test_nothing_of_the_song_is_lost_when_they_are_woken(self):
        def played(ms):
            self.setUp()
            h = self.session(songs=1, seconds=8)
            self.play_pause()
            self.wait(3000)
            ms and self.standstill(ms)
            self.wait(9000 + ms)
            return frames(h)

        calm, woken = played(0), played(1080)
        self.assertEqual(len(woken) - len(calm), 55, 'only the silence ahead of the new start is added')
        self.assertEqual(calm[-300:], woken[-300:])
        cut = next(n for n, (a, b) in enumerate(zip(calm, woken)) if a != b)
        self.assertEqual(calm[cut + 20:], woken[cut + 75:])

    def test_headphones_that_take_less_than_the_reserve(self):
        """Nobody knows how much AirPods take. If theirs is full, the radio has to wait for them; then the
        player keeps what they take, and nothing else changes.
        """
        self.kept = 2
        for room in (250, 420, 700):
            self.setUp()
            self.leave_out_the_sound()
            h = self.session(songs=2, seconds=30)
            usual = self.packet_out

            def packet_out(*a, room=room):
                self.flow_delay = 6 if not h.heard else max(
                    6, round(self.listen(h)[1] + h.heard[-1][0] - self.now - room)
                )
                usual(*a)

            self.packet_out = packet_out
            self.play_pause()
            self.wait(7000)
            self.assertEqual((self.listen(h)[0], self.starts(h)), ([], 1))
            self.go(INFO)
            t = self.texts()
            self.assertIn('53 separate', t, 'a lower quality')
            now = t[t.index('Kept ready / least') + 1]
            self.assertNotIn('/', now, 'it was never full')
            self.assertLess(int(now.split()[0]), room + 60)
            self.assertEqual([self.number(n) for n in ('Gaps', 'Longest delay', 'Restarts')], [0, 0, 0])
            self.go(PLAYER)
            self.play_pause()
            self.until(lambda: h.stream == 'open', 1200, 'the pause')
            self.wait(1500)
            self.play_pause()
            self.plays(h, f'after a pause, room for {room} ms', 2500)
            self.go(PLAYER)
            self.press('/next.bin')
            self.wait(2500)
            self.assertEqual(self.names()[-1], 2)
            self.go(INFO)
            self.assertTrue(self.says('53 separate'), self.show())
            self.plays(h, 'after a skip', 2500)
            del self.packet_out
            self.finish()

    def test_a_pause_while_they_are_woken(self):
        self.taps_while_they_are_woken('pause')

    def test_next_while_they_are_woken(self):
        self.taps_while_they_are_woken('next')

    def test_another_quality_while_they_are_woken(self):
        self.taps_while_they_are_woken('quality')

    def test_they_leave_while_they_are_woken(self):
        self.taps_while_they_are_woken('leave')

    def taps_while_they_are_woken(self, *each):
        for ms in (0, 30, 120, 210, 260, 400):
            for what in each:
                self.setUp()
                self.leave_out_the_sound()
                h = self.session(songs=2, seconds=30)
                self.play_pause()
                self.wait(2000)
                self.standstill(1080)
                self.wait(1080 + ms)
                if what == 'pause':
                    self.go(PLAYER)
                    self.play_pause()
                    self.wait(1500)
                    self.quiet(h, f'pause after {ms} ms', 1500)
                    self.play_pause()
                if what == 'next':
                    self.go(PLAYER)
                    self.press('/next.bin')
                if what == 'quality':
                    self.go(SOUND)
                    self.press('Quality')
                if what == 'leave':
                    self.leave()
                    self.wait(1500)
                    self.go(PLAYER)
                    self.play_pause()
                    self.wait(3000)
                self.wait(1000)
                self.plays(h, f'{what} after {ms} ms', 2500)
                self.go(PLAYER)
                self.assertTrue(self.says('Playing', 'Tone 2' if what == 'next' else 'Tone 1'), self.show())
                self.finish()

    def test_headphones_that_cannot_be_paused_are_woken_as_far_as_possible(self):
        for how in ('refuse', 'silent'):
            self.setUp()
            self.leave_out_the_sound()
            h = self.session(headphones=Headphones(pause=how, quiet=0), songs=2, seconds=30)
            self.play_pause()
            self.wait(2000)
            asked = h.signals.count((0, 9))
            self.standstill(1080)
            self.wait(5000)
            self.plays(h, f'pause: {how}', 2000)
            self.assertLess(h.signals.count((0, 9)) - asked, 3)
            self.finish()

    def test_no_memory_for_the_rest_between_pause_and_start(self):
        """Then there is no timer for it, and they are started at once instead of never."""
        self.leave_out_the_sound()
        h = self.session(songs=2, seconds=30)
        self.play_pause()
        self.wait(2000)
        starts = self.starts(h)
        self.refuse = lambda n: n == 4 and h.stream == 'open'
        self.standstill(1080)
        self.wait(1080 + 250)
        self.assertGreater(self.refused, 0)
        self.refuse = None
        self.assertEqual(self.starts(h) - starts, 1)
        self.plays(h, 'started at once', 2000)
        self.finish()

    def test_a_standstill_between_the_start_and_the_music(self):
        """The headphones have accepted START and got a part of the silence that goes ahead, or all of it. No
        clock runs yet.
        """
        for packets in (1, 4, 8, 11):
            self.setUp()
            self.leave_out_the_sound()
            h = self.session(songs=2, seconds=30)
            self.play_pause()
            self.wait(3000)
            self.play_pause()
            self.wait(2000)
            sent, starts = len(h.media), self.starts(h)
            self.play_pause()
            self.until(lambda: len(h.media) - sent >= packets, 3000, 'the silence')
            self.block(1080)
            self.wait(2500)
            self.plays(h, f'after {packets} packets of silence', 2000)
            self.assertEqual((self.starts(h) - starts, self.number('Restarts')), (2, 1))
            self.finish()

    def radio_hole(self, ms):
        """Nothing gets through. Afterwards everything arrives at once, in its order. That a channel was
        closed (6) is the band's own news and needs no radio.
        """
        if 'event' in vars(self):
            return
        kept = []
        self.event = lambda cid, number, data: type(self).event(
            self, cid, number, data
        ) if number == 6 else kept.append((type(self).event, (cid, number, data)))
        self.packet_out = lambda *a: kept.append((type(self).packet_out, a))

        def over():
            del self.event, self.packet_out
            [f(self, *a) for f, a in kept]

        self.at(ms, over)

    def test_a_hole_in_the_radio_at_the_change_of_the_song(self):
        """It begins some packets before the end, so that the next song's first packet is late as well; no
        clock runs yet.
        """
        self.hole_at_the_change(12)

    def test_a_hole_in_the_radio_right_before_the_change_of_the_song(self):
        self.hole_at_the_change(5)

    def test_a_hole_in_the_radio_just_at_the_change_of_the_song(self):
        self.hole_at_the_change(1)

    def hole_at_the_change(self, *each):
        self.leave_out_the_sound()
        h = self.session(songs=1, seconds=3)
        self.play_pause()
        self.wait(6000)
        whole = len(h.media)
        self.finish()
        for early in each:
            for ms, anew in ((250, 0), (1080, 1), (2500, 1)):
                self.setUp()
                self.leave_out_the_sound()
                h = self.session(songs=3, seconds=3)
                self.play_pause()
                self.until(lambda: len(h.media) >= whole - early, 9000, 'the end of the song')
                self.radio_hole(ms)
                self.wait(ms + 700)
                self.assertEqual(self.names(), [1, 2])
                self.plays(h, f'the second song, {ms} ms from {early} packets before the end', 1800)
                self.assertEqual(self.number('Restarts'), anew)
                self.until(lambda: len(self.played) == 3, 6000, 'the third song')
                self.wait(400)
                self.plays(h, 'the third song', 2000)
                self.finish()

    def test_pause_while_the_task_stands_still(self):
        """The music hangs, so the listener taps Pause or takes an AirPod out. Then nobody touches anything:
        it must stay quiet.
        """
        for how, since, when in (
            ('page', 3000, 300), ('page', 3000, 900), ('AirPod', 1500, 5), ('AirPod', 1511, 5),
            ('screen off', 1500, 5), ('screen off', 1507, 700)
        ):
            self.setUp()
            self.leave_out_the_sound()
            h = self.session(songs=3, seconds=30)
            self.play_pause()
            self.wait(since)
            self.go(PLAYER)
            how == 'screen off' and self.hide_app()
            self.block(1080)
            self.wait(when)
            self.play_pause() if how == 'page' else self.button(0x46)
            self.wait(3500)
            links = len(self.channels)
            self.quiet(h, f'{how}, {when} ms into it', 12000)
            self.shown or self.show_app()
            self.quiet(h, 'the page is open again', 6000)
            self.assertEqual(len(self.channels), links, 'called the headphones again')
            self.assertTrue(self.says('Paused', 'Tone 1'), self.show())
            self.play_pause()
            self.plays(h, 'then Play', 2500)
            self.finish()

    def test_next_while_the_task_stands_still(self):
        self.taps_while_it_stands_still('next')

    def test_next_and_pause_while_the_task_stands_still(self):
        self.taps_while_it_stands_still('next, pause')

    def test_previous_and_pause_while_the_task_stands_still(self):
        self.taps_while_it_stands_still('previous, pause')

    def test_forward_while_the_task_stands_still(self):
        self.taps_while_it_stands_still('forward')

    def test_quality_while_the_task_stands_still(self):
        self.taps_while_it_stands_still('quality')

    def test_pause_and_play_while_the_task_stands_still(self):
        self.taps_while_it_stands_still('pause, play')

    def taps_while_it_stands_still(self, *each):
        for what in each:
            for when in (0, 300, 1000):
                self.setUp()
                self.leave_out_the_sound()
                h = self.session(songs=4, seconds=30)
                self.play_pause()
                self.wait(2500)
                self.go(PLAYER)
                self.press('/next.bin')
                self.wait(2500)
                self.block(1080)
                self.wait(when)
                song = 2
                for one in what.split(', '):
                    if one == 'next':
                        self.go(PLAYER)
                        self.press('/next.bin')
                        song = 3
                    if one == 'previous':
                        self.go(PLAYER)
                        self.press('/previous.bin')
                        song = 1
                    if one in ('pause', 'play'):
                        self.go(PLAYER)
                        self.play_pause()
                    if one == 'forward':
                        self.go(TIME)
                        self.press('+10')
                    if one == 'quality':
                        self.go(SOUND)
                        self.press('Quality')
                self.wait(3500)
                self.go(PLAYER)
                if what.endswith('pause'):
                    self.quiet(h, f'{what} after {when} ms', 7000)
                    self.assertTrue(self.says('Paused'), self.show())
                    self.play_pause()
                self.plays(h, f'{what} after {when} ms', 2500)
                self.assertTrue(self.says('Playing', f'Tone {song}'), self.show())
                self.assertEqual(self.file_number(), song)
                self.finish()

    def test_the_radio_dies_right_after_the_start(self):
        """START was accepted, then nothing gets through. The page gives up after 5 s, in its own task: it
        must not send anything itself.
        """
        self.leave_out_the_sound()
        h = self.session(songs=2, seconds=30)
        usual = h.reply

        def reply(d):
            if d[0] & 3 == 0 and d[1] & 63 == 7:
                self.flow_delay = 8000
            return usual(d)

        h.reply = reply
        self.play_pause()
        self.wait(9000)
        self.flow_delay = 6
        h.reply = usual
        self.wait(9000)
        self.assertTrue(self.says('No answer') or self.says('Playing'), self.show())
        self.says('Playing') or self.play_pause()
        self.plays(h, 'once the radio works again', 9000)
        self.finish()

    def test_a_standstill_right_after_the_last_packet(self):
        """All was sent, but the end has not been noticed yet. That is not a song that cannot be read, and
        nothing may start by itself.
        """
        self.after_the_last_packet()

    def test_a_standstill_right_after_the_last_packet_with_a_second_ready(self):
        self.kept = 2
        self.after_the_last_packet()

    def after_the_last_packet(self):
        self.leave_out_the_sound()
        h = self.session(songs=1, seconds=3)
        self.play_pause()
        self.wait(6000)
        whole = len(h.media)
        self.finish()
        for order, songs in (('Repeat one', 2), ('In order', 1), ('In order', 2)):
            for early in (0, 1, 3):
                self.setUp()
                self.leave_out_the_sound()
                h = self.session(songs=songs, seconds=3)
                if order == 'Repeat one':
                    self.go(PLAYER)
                    self.press_order()
                    self.press_order()
                    self.assertTrue(self.says('Repeat one'), self.show())
                    self.go(PLAYER)
                self.play_pause()
                self.until(lambda: len(h.media) >= whole - early, 9000, 'the end of the song')
                starts = self.starts(h)
                self.block(700)
                self.wait(1500)
                self.assertFalse(self.says("Can't read it"), self.show())
                # woken, they get what they had not played yet; without a reserve they had played all
                rest = [1] * (self.starts(h) - starts)
                self.assertLess(len(rest), 2)
                rest = rest if self.kept else []
                if order == 'Repeat one':
                    self.assertEqual(self.names(), [1, 1] + rest)
                    self.plays(h, 'the second round', 2000)
                # the second one may have been sent already
                elif songs == 2:
                    self.assertIn(self.names(), ([1, 1, 2], [1, 2, 1, 2]) if rest else ([1, 2],))
                    self.plays(h, 'the second song', 2000)
                else:
                    links = len(self.channels)
                    self.wait(1500)
                    self.quiet(h, 'after the last song', 14000)
                    self.assertEqual(
                        (self.names(), len(self.channels)), ([1] + rest, links), 'began by itself'
                    )
                self.finish()

    def test_no_endless_new_starts_if_they_refuse_the_pause(self):
        self.starts_after_a_standstill('refuse')

    def test_no_endless_new_starts_if_they_never_answer_the_pause(self):
        self.starts_after_a_standstill('silent')

    def test_no_endless_new_starts_if_the_radio_is_slow(self):
        self.starts_after_a_standstill('ok')

    def starts_after_a_standstill(self, *each):
        """Headphones that refuse or never answer the pause, and a radio that needs long after every START."""
        for how in each:
            for slow in (6, 450, 1500):
                self.setUp()
                self.leave_out_the_sound()
                h = self.session(headphones=Headphones(pause=how, quiet=0), songs=2, seconds=30)
                self.play_pause()
                self.wait(3000)
                usual, since = h.reply, [0]

                def reply(d):
                    if d[0] & 3 == 0 and d[1] & 63 == 7:
                        since[0] = len(h.media)
                    return usual(d)

                def packet_out(*a):
                    self.flow_delay = slow if len(h.media) - since[0] < 4 else 6
                    Hard.packet_out(self, *a)

                h.reply, self.packet_out = reply, packet_out
                self.block(1080)
                starts, pauses = self.starts(h), h.signals.count((0, 9))
                self.wait(12000)
                self.assertLess(self.starts(h) - starts, 5)
                self.assertLess(h.signals.count((0, 9)) - pauses, 5)
                self.plays(h, f'pause: {how}, a radio that takes {slow} ms', 3000)
                del self.packet_out
                self.finish()

    def test_the_music_goes_first_while_headphones_are_there(self):
        """The band's program for the phone (105) would take the processor from it. Without headphones
        everything is as the firmware has it.
        """
        h = self.again()
        self.leave_out_the_sound()
        self.real_owner()
        self.start_app()
        self.assertEqual(self.priority, 103)
        self.wait(2500)
        self.go(BLUETOOTH)
        self.press('Reconnect')
        self.until(lambda: self.says('Connected'), 9000, 'the connection')
        self.assertEqual(self.priority, 106)
        self.go(PLAYER)
        for n in range(2):
            self.play_pause()
            self.plays(h, 'music', 2000)
            self.assertEqual(self.priority, 106)
            self.play_pause()
            self.wait(5000)
            self.assertEqual(self.priority, 106, 'in a pause')
        self.leave()
        self.wait(1500)
        self.assertEqual(self.priority, 103, 'the headphones have left')
        self.play_pause()
        self.plays(h, 'connected again', 9000)
        self.assertEqual(self.priority, 106)
        self.switch_off()
        self.wait(1500)
        self.switch_on()
        self.wait(3000)
        self.assertEqual(self.priority, 103)
        self.go(PLAYER)
        self.play_pause()
        self.plays(h, 'after Bluetooth was off', 9000)
        self.assertEqual(self.priority, 106)
        self.go(BLUETOOTH)
        self.press('Disconnect')
        self.wait(3000)
        self.assertEqual(self.priority, 103, 'disconnected by hand')

    def test_how_many_messages_an_upload_may_have_under_way(self):
        """15 only in the dark and without music. While the stream is started anew it still counts as music:
        the phone was told 15 just then.
        """
        fn, = {v & ~1 for k, v in self.symbols.items() if k.endswith('4Band4pace')}
        pace = lambda: self.raw(fn, 0x200D0000) & 255
        self.leave_out_the_sound()
        h = self.session(songs=3, seconds=30)
        self.wait(6000)
        self.assertEqual(pace(), 3)
        self.hide_app()
        self.assertEqual(pace(), 15)
        self.show_app()
        self.play_pause()
        self.wait(2500)
        self.assertEqual(pace(), 1)
        self.hide_app()
        pace()
        self.wait(11000)
        self.assertEqual(pace(), 4)
        for lit, may in ((False, {1, 4}), (True, {1})):
            self.shown or self.show_app()
            self.go(PLAYER)
            lit or self.hide_app()
            self.wait(500)
            starts, told = self.starts(h), set()
            self.block(1080)
            for _ in range(120):
                self.wait(20)
                told.add(pace())
            self.assertEqual(self.starts(h) - starts, 1)
            self.assertLessEqual(told, may, f'screen on: {lit}')
            self.wait(12000)
        self.shown or self.show_app()
        self.go(PLAYER)
        self.press('/next.bin')
        told = set()
        for _ in range(60):
            self.wait(20)
            told.add(pace())
        self.assertEqual(told, {1}, 'at a change of the song')
        self.play_pause()
        self.hide_app()
        self.wait(6000)
        self.assertEqual(pace(), 15, 'paused, in the dark')
        self.show_app()
        self.assertEqual(pace(), 3, 'paused, with the screen on')
        self.finish()

    def test_every_play_has_its_own_new_starts(self):
        """The radio hangs after each START, until the listener gives up. Later it works, but the task stands
        still once before the music.
        """
        self.leave_out_the_sound()
        h = self.session(songs=2, seconds=30)
        self.play_pause()
        self.wait(3000)
        self.play_pause()
        self.wait(2000)
        usual, since, slow, starts = h.reply, [0], [700], self.starts(h)

        def reply(d):
            if d[0] & 3 == 0 and d[1] & 63 == 7:
                since[0] = len(h.media)
            return usual(d)

        def packet_out(*a):
            self.flow_delay = slow[0] if len(h.media) - since[0] < 4 else 6
            Hard.packet_out(self, *a)

        h.reply, self.packet_out = reply, packet_out
        self.play_pause()
        self.until(lambda: self.starts(h) - starts == 4, 9000, 'three new starts')
        self.wait(50)
        self.play_pause()
        self.wait(3000)
        slow[0] = 6
        self.wait(3000)
        sent = len(h.media)
        self.play_pause()
        self.until(lambda: len(h.media) - sent >= 4, 3000, 'the silence')
        self.block(1080)
        self.wait(2500)
        self.plays(h, 'the next Play', 2000)
        del self.packet_out
        self.finish()

    def test_the_storage_gets_busy_while_a_song_is_opened(self):
        """Right after its first bytes were read, somebody else gets the storage. The Bluetooth task must see
        that and not wait in line.
        """
        for what in ('play', 'next', '+10'):
            for ms in (300, 1000):
                self.setUp()
                self.leave_out_the_sound()
                h = self.session(songs=3, seconds=30)
                self.play_pause()
                self.wait(3000)
                what == 'play' and (self.play_pause(), self.wait(1500))
                old, armed = set(self.fds), [2048]

                def on_read(fd, count, ms=ms):
                    if armed[0] > 0 and fd not in old and '/s0' in self.fds[fd][0]:
                        armed[0] -= count
                        armed[0] <= 0 and self.storage_busy(ms)

                self.on_read = on_read
                if what == 'play':
                    self.play_pause()
                elif what == 'next':
                    self.go(PLAYER)
                    self.press('/next.bin')
                else:
                    self.go(TIME)
                    self.press('+10')
                self.wait(ms + 1500)
                self.assertLessEqual(armed[0], 0, 'the storage was never busy')
                self.plays(h, f'{what}, {ms} ms', 2500)
                self.finish()

    def test_play_while_the_storage_is_busy(self):
        self.leave_out_the_sound()
        h = self.session(songs=3, seconds=30)
        self.storage_busy(1000)
        self.play_pause()
        self.wait(900)
        self.assertEqual(h.heard, [])
        self.assertTrue(self.says('Loading'), self.show())
        self.wait(500)
        self.plays(h, 'once it is free', 2000)
        self.storage_busy(1000)
        self.go(PLAYER)
        self.press('/next.bin')
        self.wait(2500)
        self.assertTrue(self.says('Tone 2', 'Playing'), self.show())
        self.assertEqual(self.listen(h)[0], [], 'the old song goes on until the new one can begin')
        self.assertEqual(self.file_number(), 2)
        self.storage_busy(1000)
        self.press('/next.bin')
        self.wait(300)
        self.play_pause()
        self.wait(2000)
        self.quiet(h, 'paused before the new song could begin', 1500)
        self.play_pause()
        self.plays(h, 'then play', 2500)
        self.assertEqual(self.file_number(), 3)
        self.finish()

    def test_the_next_song_was_opened_but_not_read_yet(self):
        """The storage is blocked from the moment its file is open until after the song before it has ended.
        """
        self.leave_out_the_sound()
        h = self.session(songs=3, seconds=3)
        opened = self.f_open

        def f_open():
            fd = opened()
            '/s002' in self.opened[-1] and self.at(0, lambda: self.storage_busy(4500))
            return fd

        self.f_open = f_open
        self.hook(0x0C39547C, lambda: self.f_open())
        self.play_pause()
        self.wait(9500)
        self.assertEqual([n[-7:-4] for n in self.played][:3], ['001', '002', '003'], 'a song was passed over')
        self.finish()

    def test_a_song_ends_while_another_one_waits_for_the_storage(self):
        self.leave_out_the_sound()
        h = self.session(songs=4, seconds=3)
        self.play_pause()
        self.until(lambda: self.music(h) > 2.5, 5000, 'the last half second')
        self.storage_busy(1000)
        self.go(LIBRARY)
        self.press('Tone 3')
        self.wait(2500)
        self.assertTrue(self.says('Tone 3', 'Playing'), self.show())
        self.assertEqual([n[-7:-4] for n in self.played][:2], ['001', '003'])
        self.finish()

    def test_deleting_while_the_storage_is_busy(self):
        self.leave_out_the_sound()
        h = self.session(songs=3, seconds=30)
        self.play_pause()
        self.wait(2000)
        self.go(SONG)
        self.press('Delete song')
        self.storage_busy(1000)
        self.press('Tap again')
        self.wait(800)
        self.assertEqual(len([n for n in self.files if '/s0' in n]), 3, 'its file is still open')
        self.wait(3000)
        self.assertEqual(len([n for n in self.files if '/s0' in n]), 2)
        self.go(PLAYER)
        self.assertTrue(self.says('Tone 2', 'Playing'), self.show())
        self.plays(h, 'the next song', 1500)
        self.finish()

    def test_deleting_after_bluetooth_was_switched_off(self):
        for busy in (0, 300):
            self.setUp()
            self.leave_out_the_sound()
            self.real_owner()
            h = self.session(songs=3, seconds=30)
            self.play_pause()
            self.wait(2000)
            busy and self.storage_busy(busy)
            self.switch_off()
            self.wait(1000)
            self.go(SONG)
            self.press('Delete song')
            self.press('Tap again')
            self.wait(1500)
            if not busy:
                self.assertEqual(len([n for n in self.files if '/s0' in n]), 2, 'without Bluetooth')
                continue
            self.assertEqual(
                len([n for n in self.files if '/s0' in n]), 3, 'its file could not be closed yet'
            )
            self.switch_on()
            self.wait(3000)
            if len([n for n in self.files if '/s0' in n]) == 3:
                self.go(SONG)
                self.press('Delete song')
                self.press('Tap again')
                self.wait(1500)
            self.assertEqual(len([n for n in self.files if '/s0' in n]), 2)

    def test_something_else_comes_next_after_all(self):
        """Near its end the next song is already in memory. Then the order changes, or its pack is built anew.
        """
        self.leave_out_the_sound()
        h = self.session(songs=3, seconds=8)
        self.play_pause()
        self.until(lambda: self.music(h) > 7, 9000, 'the last second')
        self.assertTrue(self.opened[-1].endswith('s002.bin'), self.opened[-3:])
        self.go(PLAYER)
        self.press_order()
        self.press_order()
        self.assertTrue(self.says('Repeat one'), self.show())
        self.wait(3000)
        self.assertEqual([n[-7:-4] for n in self.played], ['001', '001'])
        self.until(lambda: self.music(h) > 15, 9000, 'the last second')
        self.press_order()
        self.press_order()
        self.press_order()
        self.assertTrue(self.says('Repeat all'), self.show())
        self.wait(300)
        self.hide_app()
        before = len(self.opened)
        self.install(
            730418301,
            pack(
                [
                    ('Tone 1', 'Artist 1', tone(300, 8)),
                    ('New', 'Another', tone(600, 8)),
                    ('New 2', 'Another', tone(700, 8))
                ]
            )
        )
        self.show_app()
        self.wait(3000)
        self.assertIn(f'{MARKET}/730418301/s002.bin', self.opened[before:], 'the old bytes would be played')
        self.go(PLAYER)
        self.assertTrue(self.says('New', 'Playing'), self.show())
        self.finish()

    def test_a_long_pause(self):
        """On the real band 2 minutes work. Here also ten and an hour, and headphones that give up the stream
        or leave meanwhile.
        """
        self.leave_out_the_sound()
        h = self.session(songs=3, seconds=30)
        self.play_pause()
        self.until_heard(h)
        self.wait(1500)

        def pause(minutes, meanwhile=lambda: None):
            self.play_pause()
            self.wait(900)
            before = self.now_page()
            self.assertIn('Paused', before)
            self.hide_app()
            self.quiet(h, 'in the pause', minutes * 30000)
            meanwhile()
            self.quiet(h, 'in the pause', minutes * 30000)
            self.show_app()
            return before

        for minutes in (2, 10, 60):
            self.assertEqual(pause(minutes), self.now_page(), 'the place in the song')
            self.play_pause()
            self.plays(h, f'after {minutes} minutes', 2500)
        pause(10, lambda: (h.hung_up(), self.headphones_say(h, bytes([0x20, 10, 4]))))
        self.play_pause()
        self.plays(h, 'after they gave up the stream', 9000)
        pause(10, self.leave)
        self.play_pause()
        self.plays(h, 'after they had left', 9000)
        self.finish()

    def test_a_late_answer_to_the_pause(self):
        h = self.session(songs=2, seconds=30)

        def late(d, usual):
            a = usual(d)
            self.at(4000, lambda: self.headphones_say(h, a))

        self.first_answer(h, 9, late)
        self.play_pause()
        self.until_heard(h)
        self.play_pause()
        self.wait(6000)
        for n in range(2):
            self.play_pause()
            self.plays(h, f'Play number {n + 1}')
            self.play_pause()
            self.wait(700)
        self.finish()

    def test_a_question_that_is_never_answered(self):
        """The headphones broke off the stream and leave the question about a new one open."""
        self.leave_out_the_sound()
        h = self.session(songs=2, seconds=30)
        self.play_pause()
        self.until_heard(h)
        h.hung_up()
        self.headphones_say(h, bytes([0x20, 10, 4]))
        self.wait(1500)
        left = [1]
        self.first_answer(h, 1, lambda d, usual: None)
        self.play_pause()
        self.wait(9000)
        self.assertTrue(self.says('Tone 1'), self.show())
        self.plays(h, 'by itself, over a new connection', 5000)
        self.play_pause()
        self.wait(700)
        h.hung_up()
        self.headphones_say(h, bytes([0x20, 10, 4]))
        self.wait(1500)
        h.silent = True
        self.play_pause()
        self.wait(12000)
        self.assertTrue(self.says('Connecting'), self.show())
        self.wait(18000)
        self.assertTrue(self.says('No answer'), 'headphones that never answer: ' + self.show())
        h.silent = False
        self.go(BLUETOOTH)
        self.assertTrue(self.says('Reconnect'), self.show())
        self.go(PLAYER)
        self.play_pause()
        self.plays(h, 'once they answer again', 9000)
        self.finish()

    def test_no_memory_at_the_first_opening(self):
        h = self.again()
        self.refuse = lambda n: n > 16000
        self.start_app()
        self.wait(1000)
        self.assertGreater(self.refused, 0)
        self.assertFalse(self.says('Playing'))
        self.hide_app()
        self.wait(200)
        self.refuse = None
        self.show_app()
        self.play_pause()
        self.plays(h, 'the second opening', 6000)
        self.finish()

    def off_and_on(self, before, records=True):
        h = self.again()
        self.real_owner()
        self.start_app()
        self.play_pause()
        self.until_heard(h, ms=8000)
        before(h)
        self.switch_off()
        if not records:
            self.records_are_gone()
        self.wait(3000)
        self.go(BLUETOOTH)
        self.assertTrue(self.says('off'), self.show())
        self.switch_on()
        self.wait(2000)
        self.play_pause()
        if h.stream != 'playing':
            self.wait(3000)
            self.says('Playing') or self.play_pause()
        self.plays(h, 'after Bluetooth came back', 6000)
        self.assertEqual(self.announced(), OURS, 'each service is announced once')
        self.assertEqual(len(self.tables()), 2, 'the player is signed up once')

    def test_bluetooth_off_and_on(self):
        self.off_and_on(lambda h: None)

    def test_bluetooth_off_and_on_without_records(self):
        self.off_and_on(lambda h: None, records=False)

    def after_the_battery_saver(self, same):
        h = self.again()
        self.real_owner()
        self.start_app()
        self.play_pause()
        self.until_heard(h, ms=8000)
        self.hide_app()
        self.battery_saver(same)
        self.show_app()
        self.wait(3000)
        self.go(BLUETOOTH)
        self.assertFalse(self.says('off'), self.show())
        self.play_pause()
        self.plays(h, 'after the battery saver', 8000)
        self.assertEqual(self.announced(), OURS, 'each service is announced once')
        self.assertEqual(len(self.tables()), 2, 'the player is signed up once')
        return h

    def test_battery_saver(self):
        self.after_the_battery_saver(same=True)

    def test_battery_saver_twice(self):
        h = self.after_the_battery_saver(same=False)
        self.hide_app()
        self.battery_saver(same=True)
        self.show_app()
        self.wait(3000)
        self.play_pause()
        self.plays(h, 'after the second time', 8000)
        self.assertEqual((self.announced(), len(self.tables())), (OURS, 2))

    def test_pairing_after_the_battery_saver(self):
        self.real_owner()
        self.tones(2, 30)
        new = Headphones()
        new.clock = lambda: self.now
        self.found = [(AIRPODS, new)]
        self.start_app()
        self.hide_app()
        self.battery_saver(same=True)
        self.show_app(BLUETOOTH)
        self.until(lambda: not self.says('off'), 5000, 'Bluetooth')
        self.press('Search')
        self.until(lambda: self.says(AIRPODS_CARD), 5000, 'the headphones')
        self.press(AIRPODS_CARD)
        self.until(lambda: self.says('Connected'), 15000, 'the connection')
        self.go(PLAYER)
        self.play_pause()
        self.plays(new, 'the newly paired headphones', 8000)

    def test_bluetooth_off_while_the_page_holds_the_core(self):
        self.off_and_on(lambda h: self.hold(20))

    def test_bluetooth_off_while_the_sound_waits(self):
        def before(h):
            run = next(v for k, v in self.symbols.items() if k.endswith('audio_wake_work'))
            self.play_pause()
            self.wait(1500)
            self.play_pause()
            self.until(lambda: any(w[0] & ~1 == run & ~1 for w in self.work), 3000, 'the sound to be woken')
            self.hold(20)
            self.wait(1)

        self.off_and_on(before)

    def test_settings_after_another_player_was_in_the_way(self):
        h = self.session(seconds=8)
        self.go(PLAYER)
        self.press_order()
        self.go(LIBRARY)
        self.press('Tone 3')
        self.wait(3000)
        self.play_pause()
        self.hide_app()
        kept = dict(self.files)
        self.setUp()
        self.files = dict(kept)
        self.w(0x200D6200, CB | 1)
        self.start_app()
        self.assertTrue(self.says('Restart'))
        self.hide_app()
        self.assertEqual(self.files[SETTINGS], kept[SETTINGS])

    def test_headphones_start_the_stream_themselves(self):
        h = self.session(songs=2, seconds=30)
        h.stream = 'playing'
        self.headphones_say(h, bytes([0x50, 7, 4]))
        self.quiet(h, 'nobody pressed Play')
        self.play_pause()
        self.plays(h, 'then Play')
        self.finish()

    def test_headphones_refuse_to_start_once(self):
        h = self.session(songs=2, seconds=30)
        self.first_answer(h, 7, lambda d, usual: bytes([d[0] & 0xF0 | 3, 7, d[2], 0x31]))
        self.play_pause()
        self.wait(2000)
        self.assertFalse(self.says('Playing'), self.show())
        self.play_pause()
        self.plays(h, 'the next Play')
        self.finish()

    def test_cancel_while_connecting(self):
        h = self.session(seconds=30)
        self.go(BLUETOOTH)
        self.press('Disconnect')
        self.wait(3000)
        self.slow_dial(6000)
        self.play_pause()
        self.wait(1000)
        self.go(BLUETOOTH)
        self.press('Cancel')
        self.wait(12000)
        self.assertEqual(h.media, [], self.now_page())

    def test_the_headphone_button_after_a_dropped_stream(self):
        h = self.session(songs=2, seconds=30)
        told, usual = [], h.control_reply

        def watch():
            self.control(bytes([0x50, 0x11, 0x0E, 3, 0x48, 0, 0, 0x19, 0x58, 0x31, 0, 0, 5, 1, 0, 0, 0, 0]))

        def reply(d):
            if d[0] & 2 and d[9:10] == b'\x31' and d[13] == 1:
                told.append(d[14])
                d[3] == 13 and self.at(5, watch)
            return usual(d)

        h.control_reply = reply
        watch()
        self.play_pause()
        self.until_heard(h)
        h.hung_up()
        self.headphones_say(h, bytes([0x50, 8, 4]))
        self.wait(2000)
        self.assertEqual(told[-1], 2, 'the headphones believe that music plays')
        self.button(0x44)
        self.plays(h, 'their button')
        self.finish()

    def test_packs_change_while_play_waits(self):
        h = self.session(songs=2, seconds=30)
        self.go(BLUETOOTH)
        self.press('Disconnect')
        self.wait(3000)
        keep = self.slow_dial(6000)
        self.go(LIBRARY)
        self.press('Tone 2')
        self.wait(500)
        self.hide_app()
        self.install(730418299, pack([('Other', 'Someone', tone(900, 8))]))
        self.show_app(PLAYER)
        self.dial = keep
        self.wait(9000)
        self.assertTrue(self.says('Tone 2', 'Playing'), self.show())
        self.assertTrue([n for n in self.played if '/s0' in n][-1].endswith('730418301/s002.bin'))
        self.finish()

    def test_no_old_error_while_connecting(self):
        h = self.session(songs=1, seconds=30)
        self.files[f'{MARKET}/730418301/s001.bin'] = b''
        self.play_pause()
        self.wait(500)
        self.tones(1, 30)
        self.leave()
        self.wait(1500)
        self.slow_dial(4000)
        self.play_pause()
        self.wait(1500)
        self.assertTrue(self.says('Connecting'), self.show())

    def test_disconnect_at_any_moment(self):
        for ms in range(0, 400, 50):
            self.setUp()
            h = self.again(songs=1)
            self.start_app()
            self.go(BLUETOOTH)
            self.press('Reconnect')
            self.wait(ms)
            label = next((x for x in ('Disconnect', 'Cancel') if self.says(x)), None)
            label and self.press(label)
            self.wait(1500)
            if label == 'Disconnect':
                self.assertFalse(
                    any(v[3] for v in self.channels.values()), f'a channel is left open after {ms} ms'
                )
            for _ in range(2):
                if self.says('Reconnect'):
                    self.press('Reconnect')
                    self.wait(1500)
            self.assertTrue(self.says('Connected'), f'{ms} ms, {label}: {self.show()}')


class Random(Hard):
    """One session: random things happen, then everything is calm again and must work. Even numbers have
    AirPods: they must never get too much, and nobody switches the reserve on.
    """
    first = frozenset()
    scan = 0

    def runTest(self):
        pass

    def setUp(self):
        super().setUp()
        self.story = []
        self.leave_out_the_sound()

    def up(self, psm=None):
        return [
            c for c,
            v in self.channels.items() if v[3] and (
                psm is None or v[0] == psm and c in getattr(self, 'ready', ())
            )
        ]

    def control(self, d):
        self.up(0x17) and super().control(d)

    def dial(self, req):
        psm, = struct.unpack('<H', self.rd(req + 2, 2))
        new = 0x40 + len(self.channels)
        if psm == 0x19 and not any(v[3] and c in self.first for c, v in self.channels.items()):
            self.first = self.first | {new}
        super().dial(req)

    def event(self, cid, number, data):
        super().event(cid, number, data)
        if number == 3:
            self.ready = getattr(self, 'ready', set()) | {cid}

    def closed(self, cid, reason=0):
        signalling = self.channels[cid][0] == 0x19 and self.channels[cid][3] and cid in self.first
        super().closed(cid, reason)
        # without its first channel the headphones drop the music and the volume as well
        if signalling:
            self.at(
                150,
                lambda: [
                    super(Random, self).closed(c, 8)
                    for c in range(cid + 1, min(cid + 3, 0x40 + len(self.channels)))
                    if self.channels[c][3] and c not in self.first
                ]
            )

    def service(self, code, p):  # a search ends by itself
        r = super().service(code, p)
        self.scan += code in (30, 31)
        if code == 30:
            mine = self.scan
            self.at(20000, lambda: self.scan == mine and self.power == 4 and self.tell(1, 0))
        return r

    def session_with(self, seed, steps=70):
        r = random.Random(seed)
        self.real_owner()
        h = self.session(
            songs=4, seconds=r.choice((3, 8)), headphones=Headphones(room=300 if seed % 2 == 0 else None)
        )
        usual = h.reply
        h.no = 0
        h.owes = False
        tid = 0
        did = self.story

        def reply(d):
            # a question they swallowed
            if d[0] & 3 == 0:
                h.owes = h.silent
            # we refused what they asked for
            if d[0] & 3 == 3 and d[1] & 63 in (7, 9):
                h.stream = 'open' if d[1] & 63 == 7 else 'playing'
            if d[0] & 3 == 0 and d[1] & 63 == 7 and h.no:
                h.no -= 1
                h.signals.append((0, 7))
                return bytes([d[0] & 0xF0 | 3, 7, d[2], 0x31])
            return usual(d)

        h.reply = reply

        def say(*b):
            self.up(0x19) and self.headphones_say(h, bytes(b))

        kinds = dict(
            tap=44, page=10, button=8, hide=6, leave=2, deaf=2, hold=8, lag=2, media=2, close=2, suspend=3,
            start=2, delay=1, flow=2, pause=1, read=2, refuse=2, off=3, packs=2, sleep=1, dead=1, missing=1,
            storage=8, still=4, block=5, radio=4, phone=5
        )
        for _ in range(steps):
            what = r.choices(list(kinds), kinds.values())[0]
            tid = (tid + 1) % 16
            note = None
            link = self.up(0x19)
            if what == 'tap' and self.shown:
                actions = sorted(
                    {
                        i[2]
                        for i in self.items
                        if i[2] and i[2] >> 24 != FORGET and not (h.room and i[2] >> 24 == RESERVE)
                    }
                )
                if actions:
                    note = r.choice(actions)
                    page = self.page
                    self.tap(note)
                    note = (page, hex(note))
            elif what == 'page' and self.shown:
                note = r.randrange(8)
                self.go(note)
            elif what == 'button' and self.up(0x17):
                note = r.choice((0x44, 0x46, 0x4B, 0x4C))
                self.button(note)
            elif what == 'hide':
                note = 'hide' if self.shown else 'show'
                self.hide_app() if self.shown else self.show_app()
            elif what == 'leave':
                note = len(self.up())
                [self.closed(c, 8) for c in sorted(self.up(), reverse=True)]
            elif what == 'deaf':
                h.answer = not h.answer
                note = h.answer
            elif what == 'hold':
                note = r.choice((1, 6, 20, 60, 150))
                self.hold(note)
            elif what == 'lag':
                self.lag = note = r.choice((0, 0, 40, 250))
            elif what == 'media' and len(link) > 1:
                note = max(link)
                self.closed(note, 0x13)
            elif what == 'close' and link:
                note = r.choice((8, 10))
                h.hung_up()
                say(tid << 4, note, 4)
            elif what == 'suspend' and link and h.stream == 'playing':
                note = 1
                h.stream = 'open'
                say(tid << 4, 9, 4)
            elif what == 'start' and link and h.stream == 'open':
                note = 1
                h.stream = 'playing'
                say(tid << 4, 7, 4)
            elif what == 'delay' and link:
                note = r.choice((0, 500, 3000))
                say(tid << 4, 13, 4, note >> 8, note & 255)
            elif what == 'flow':
                self.flow_delay = note = r.choice((6, 6, 40, 130, 600))
            elif what == 'pause':
                h.pause = note = r.choice(('ok', 'refuse', 'silent'))
            elif what == 'read':
                note = 'the next one fails'
                self.broke = 0
                self.fail_read = lambda name, at: '/s0' in name and self.broke == 0
            elif what == 'refuse':
                h.no = 1
                note = 'the next START'
            elif what == 'off':
                note = 'on' if self.power != 4 else 'off'
                if note == 'off':
                    self.scan += 1
                    self.tell(1, 0)
                    self.switch_off()
                else:
                    self.switch_on()
            elif what == 'packs':
                note = 'another pack'
                self.shown and self.hide_app()
                self.remove(730418299) if f'{MARKET}/730418299/songs.bin' in self.files else self.install(
                    730418299, pack([('Other', 'Someone', tone(900, 3))])
                )
                self.show_app(self.page)
            elif what == 'sleep' and h.stream != 'playing':
                note = '15 minutes'
                self.now += 899000
            elif what == 'dead':
                h.silent = not h.silent
                note = h.silent
            elif what == 'missing':
                n = f'{MARKET}/730418301/s00{r.randrange(1, 5)}.bin'
                note = n[-8:-4]
                self.files[n] = b'' if r.random() < .5 else self.files.get(n, b'')[:r.randrange(3000, 60000)]
            elif what == 'storage':
                note = r.choice((20, 200, 1000, 1000, 3000))
                self.storage_busy(note)
            elif what == 'phone':
                there = self.marks()
                some = r.sample(there, min(len(there), r.choice((1, 1, 2, 4))))
                note = [t for t, _, _ in some]
                self.ask_until_gone([m for _, m, _ in some])
            elif what == 'still':
                note = r.choice((100, 450, 1100))
                self.standstill(note)
            elif what == 'block':
                note = r.choice((100, 450, 1100, 2500))
                self.block(note)
            elif what == 'radio':
                note = r.choice((130, 450, 1100, 2500))
                self.radio_hole(note)
            did.append((self.now, what, note))
            self.wait(r.choice((0, 0, 1, 5, 30, 120, 400, 1500)))
        # a song that was to be deleted is gone by then, or the phone gives up
        self.assertFalse(h.broke, f'they got {h.most:.0f} ms at once')
        did.append((self.now, 'calm', ''))
        h.answer, h.silent, h.pause, h.no, self.fail_read, self.flow_delay, self.lag = True, False, 'ok', 0, None, 6, 0
        self.shown or self.show_app()
        self.wait(4000)
        self.phone_asks += 1
        self.tones(4, 8)
        self.remove(730418299)
        if self.power != 4:
            self.switch_on()
        self.wait(200)
        self.uc.mem_write(self.lock(), b'\0')
        self.shown and self.hide_app()
        self.show_app()
        self.wait(24000)
        self.go(BLUETOOTH)
        for _ in range(4):
            if self.says('Connected'):
                break
            if self.says('Cancel'):
                self.press('Cancel')
                self.wait(4000)
                self.draw()
                continue
            if self.says('Stop search'):
                self.press('Stop search')
                self.wait(1500)
            self.press('Reconnect' if self.says('Reconnect') else 'Search')
            self.wait(1500)
            card = next((i[2] for i in self.items if i[2] and i[2] >> 24 == 0x13), None)
            if card and not self.says('Connect'):
                self.tap(card)
            try:
                self.until(lambda: self.says('Connected') or self.says("Can't connect"), 20000, 'an answer')
            except AssertionError:
                pass
        self.assertTrue(self.says('Connected'), 'cannot connect any more: ' + self.show())
        self.go(LIBRARY)
        self.press('Tone 2')
        if h.owes:
            self.until(
                lambda: h.stream == 'playing', 15000, 'a new connection, because a question stayed open'
            )
        self.plays(h, 'Play from the list', 4000)
        self.play_pause()
        self.until(lambda: h.stream == 'open', 6000, 'the pause')
        self.wait(700)
        self.play_pause()
        self.plays(h, 'Play after a pause', 4000)
        self.finish()


class Storm(Hard):
    """The band and the radio hang again and again while somebody taps. After every burst there is a quiet
    moment, in which the page, the music and the files must agree. The headphones are good if the number is
    odd, difficult otherwise.
    """
    KINDS = dict(
        toggle=10, next=8, previous=5, forward=5, back=4, order=6, pick=6, quality=4, storage=14, block=10,
        radio=6, hold=5, screen=5, button=5, delete=1, wait=10, reserve=3
    )
    LABELS = dict(next='/next.bin', previous='/previous.bin', forward='+10', back='-10')
    gone = False
    slow = since = 0

    def runTest(self):
        pass

    def headphones(self, r):
        """They refuse a pause, never answer it, answer pause and start late, or the radio needs long after
        every START.
        """
        kind = r.choice(('refuse', 'silent', 'late', 'late', 'very late', 'slow radio'))
        self.story.append((0, 'headphones', kind))
        h = Headphones(
            pause=kind if kind in ('refuse', 'silent') else 'ok',
            quiet=0 if kind in ('refuse', 'silent') else 900
        )
        usual = h.reply
        times = {
            'late': ((60, 250, 700), (40, 300)), 'very late': ((1200, 2800, 3400), (300, 1500))
        }.get(kind)
        self.slow = r.choice((450, 700, 1500)) if kind == 'slow radio' else 0

        def reply(d):
            asked = d[0] & 3 == 0 and d[1] & 63
            if asked == 7:
                self.since = len(h.media)
            if not (times and asked in (7, 9)):
                return usual(d)

            def answer():
                if self.up(h):
                    a = usual(d)
                    h.signals.pop()
                    a and self.headphones_say(h, a)

            h.signals.append((0, asked))
            self.at(r.choice(times[asked == 7]), answer)
            return None

        h.reply = reply
        self.h = h
        return h

    def up(self, h):
        return any(v[0] == 0x19 and v[2] is h and v[3] for v in self.channels.values())

    def packet_out(self, buf):
        if self.slow:
            self.flow_delay = self.slow if len(self.h.media) - self.since < 4 else 6
        super().packet_out(buf)

    def burst(self, r):
        for _ in range(r.randrange(1, 5)):
            what = r.choices(list(self.KINDS), self.KINDS.values())[0]
            note = None
            if what == 'toggle':
                self.play_pause()
            elif what in self.LABELS:
                self.go(PLAYER if what in ('next', 'previous') else TIME)
                try:
                    self.press(self.LABELS[what])
                except AssertionError as e:
                    if 'not a button' not in str(e):
                        raise
                    note = 'not possible'
            elif what == 'order':
                self.go(PLAYER)
                self.press_order()
                note = next(
                    (x for x in ('In order', 'Repeat all', 'Repeat one', 'Shuffle') if self.says(x)), None
                )
            elif what == 'pick':
                self.go(LIBRARY)
                note = r.choice([t for t in self.texts() if t.startswith('Tone')] or [None])
                note and self.press(note)
            elif what == 'quality':
                self.go(SOUND)
                self.press('Quality')
            elif what == 'reserve':
                self.go(SOUND)
                self.press('Kept ready')
            elif what == 'storage':
                note = r.choice((20, 200, 1000, 1000, 2600, 4500))
                self.storage_busy(note)
            elif what == 'block':
                note = r.choice((100, 450, 700, 1100, 1100, 2500))
                self.block(note)
            elif what == 'radio':
                note = r.choice((130, 450, 490, 600, 1200, 2500))
                self.radio_hole(note)
            elif what == 'hold':
                note = r.choice((6, 20, 60, 150))
                self.hold(note)
            elif what == 'screen':
                note = 'off' if self.shown else 'on'
                self.hide_app() if self.shown else self.show_app(self.page)
            elif what == 'button':
                note = r.choice((0x44, 0x46, 0x4B, 0x4C))
                self.button(note)
            elif what == 'delete' and not self.gone:
                self.go(SONG)
                self.press('Delete song')
                self.says('Tap again') and self.press('Tap again')
                self.gone = True
            self.story.append((self.now, what, note))
            self.wait(r.choice((0, 0, 2, 15, 60, 200, 500, 1100)))

    def look(self):
        self.go(PLAYER)
        return 'loading' if self.says('Loading') else 'playing' if any(
            i[3] and i[3].endswith('/pause.bin') for i in self.items
        ) else 'quiet', self.texts()[0]

    def quiet_moment(self, h):
        self.story.append((self.now, 'quiet moment', ''))
        # difficult ones may take that long
        if self.h:
            self.slow = 0
            self.flow_delay = 6
            self.wait(9000)
        self.wait(7000)
        while self.frozen or self.storage_is_busy() or 'event' in vars(self):
            self.wait(250)
        self.shown or self.show_app(PLAYER)
        self.wait(1200)
        before = self.look()
        heard, sent = len(h.heard), len(h.media)
        self.wait(1300)
        after = self.look()
        heard, sent = len(h.heard) - heard, len(h.media) - sent
        still_open = [n[0] for n in self.fds.values() if n[1] is not None and '/s0' in n[0]]
        # the page follows what is heard, and the end of a song was sent a second before
        times = [int(t[0]) * 60 + int(t[2:]) for t in self.texts() if t[1:2] == ':']
        ends = len(times) == 2 and times[1] - times[0] <= 3
        if before == after and after[0] == 'playing':
            ends or self.assertGreater(
                heard, 40, f'the page says it plays, but {heard} of {sent} packets were heard: {self.show()}'
            )
            ends or self.assertEqual(
                after[1], f'Tone {self.names()[-1]}', 'the page names another song than the one that plays'
            )
        if before == after and after[0] == 'quiet':
            self.assertLess(sent, 6, f'the page says it is quiet: {self.show()}')
            self.assertEqual(still_open, [], 'files that stay open')
        self.assertNotEqual((before[0], after[0]), ('loading', 'loading'), f'loading for ever: {self.show()}')
        self.assertLess(len(still_open), 3)
        self.assertEqual(self.trouble[:3], [])

    def session_with(self, seed, bursts=4):
        r = random.Random(seed)
        self.kept = (0, 0, 2)[seed % 3]
        self.KINDS = {k: n for k, n in Storm.KINDS.items() if self.kept or k != 'reserve'}
        self.leave_out_the_sound()
        h = self.session(
            headphones=None if seed % 2 else self.headphones(r), songs=5, seconds=r.choice((3, 8, 8, 30))
        )
        self.play_pause()
        self.wait(1500)
        for _ in range(bursts):
            self.burst(r)
            self.quiet_moment(h)
            self.assertFalse(h.broke, f'they got {h.most:.0f} ms at once')
        self.finish()

    def setUp(self):
        super().setUp()
        self.story = []
        self.h = None


def sessions(first, count, kind=Random):
    """Runs random sessions in this process; prints one line for each."""
    kind.setUpClass()
    bad = 0
    name = 'random session' if kind is Random else 'storm'
    for seed in range(first, first + count):
        t = kind()
        t.setUp()
        start = time.monotonic()
        try:
            t.session_with(seed)
            print(f'ok   {name} {seed} ({time.monotonic() - start:.0f} s)', flush=True)
        except Exception as e:
            bad += 1
            print(
                f'FAIL {name} {seed}: {type(e).__name__} {str(e).splitlines()[0][:300] if str(e) else ""}\n     last: {t.story[-14:]}',
                flush=True
            )
        if sys.argv[1:2] in (['--seed'], ['--storm']):
            print('\n'.join(map(str, t.story)))
    return bad


def load_tests(loader, tests, pattern):
    return unittest.TestSuite(Hard(n) for n in sorted(vars(Hard)) if n.startswith('test_'))


if __name__ == '__main__':
    if sys.argv[1:2] == ['--seed']:
        sys.exit(sessions(int(sys.argv[2]), 1))
    if sys.argv[1:2] == ['--storm']:
        sys.exit(sessions(int(sys.argv[2]), 1, Storm))
    if sys.argv[1:2] == ['--sessions']:
        sys.exit(sessions(int(sys.argv[2]), int(sys.argv[3])))
    if sys.argv[1:2] == ['--storms']:
        sys.exit(sessions(int(sys.argv[2]), int(sys.argv[3]), Storm))
    if len(sys.argv) > 1 and not sys.argv[1].isdigit():
        unittest.main()
    from concurrent.futures import ThreadPoolExecutor
    for hertz in (300, 400, 500, 600, 700, 900):
        for seconds in (3, 8, 30):
            tone(hertz, seconds)
    wanted = int(sys.argv[1]) if len(sys.argv) > 1 else 48
    each = 6
    jobs = [['Hard.' + n] for n in sorted(vars(Hard)) if n.startswith('test_')] + [
        ['--sessions', str(s), str(min(each, wanted + 1 - s))] for s in range(1, wanted + 1, each)
    ] + [['--storms', str(s), '2'] for s in range(1, wanted // 2, 2)]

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
            if job[0] in ('--sessions', '--storms'):
                print(r.stdout, end='')
                r.stderr and r.returncode and print(r.stderr[-1500:])
            else:
                print(
                    f'{"ok  " if r.returncode == 0 else "FAIL"} {job[0][10:].replace("_", " ")} ({t:.0f} s)'
                )
                r.returncode and print(r.stderr)
    sys.exit(bad)
