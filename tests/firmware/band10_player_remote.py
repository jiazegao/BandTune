#!/usr/bin/env python3
"""The phone looks at the player's settings, playlists and headphones and changes them, while the player does anything it can do.

Same machine as the other scenarios: the packaged module and the band's own firmware code. The phone's messages go in
the way the Supervisor hands them over, and the answers are read as the plugin reads them. What the phone changes has to
be on the band's pages, and what the wearer changes has to be in the next answer.

usage: band10_player_remote.py; environment as for band10_player_bench.py
"""
import os, struct, subprocess, sys, time, unittest
from pathlib import Path

sys.path.insert(0, os.environ.get('BAND10_TESTS') or str(Path(__file__).resolve().parent))
from band10_player_phone import *
from band10_player_phone import Phone

# wire::Trouble, behind the status "not now"
NO_ANSWER, UNFIT, BUSY, OTHER_PLAYER, SONG_UNREADABLE, NO_HEADPHONES, LEAVING = ((10, n) for n in range(1, 8))
NOT_UNDERSTOOD, FULL = (1, 0), (2, 256)
HOME, WORK = bytes.fromhex('0A0B0C0D0E01'), bytes.fromhex('0A0B0C0D0E02')


class Remote(Phone):
    louder, delete_all, restart = Player.louder, Player.delete_all, Player.restart

    def band_says(self, page, *words):
        self.go(page)
        self.assertTrue(self.says(*words), self.show())

    def until_link(self, want, ms=15000):
        """The phone asks again and again, as the plugin does."""
        end = self.now + ms
        while (link := self.phone_sees().link).connection != want:
            self.assertLess(self.now, end, f'not {want}: {link}')
            self.wait(500)
        return link

    # --- settings
    def test_the_phone_sees_how_the_player_is_set(self):
        h = self.session(songs=3, seconds=30)
        now = self.phone_sees()
        self.assertEqual(
            (now.volume, now.quality, now.joint, now.reserve, now.sleep), (h.volume, 53, False, 0, 0)
        )
        self.assertEqual((now.orders, now.queue, now.plays, now.agreed), ([0] * 5, 0, False, (53, False)))
        self.assertEqual(vars(now.link), dict(connection='connected', searching=False, trouble=0))
        # Everything that the wearer does on the pages is in the next answer.
        self.go(SOUND)
        self.press('Quality')
        self.press('Joint stereo')
        self.press('Kept ready')
        self.louder()
        self.wait(300)
        self.go(TIME)
        self.press('Sleep timer')
        self.like('Tone 2', 'Liked', 'List 3')
        self.open_list('List 3')
        self.press_order(3)
        self.go(LIBRARY)
        self.press_order()
        now = self.phone_sees()
        self.assertEqual(
            (now.volume, now.quality, now.joint, now.reserve, now.sleep), (h.volume, 31, True, 500, 15)
        )
        self.assertEqual((now.orders, now.queue, now.plays), ([1, 0, 0, 0, 3], 0, True))
        # Joint stereo waits for the next connection, and quality does not.
        self.assertEqual(now.agreed, (31, False))
        self.assertEqual(now.song, self.keys()['Tone 2'])
        self.open_list('Liked')
        self.press('Tone 2')
        self.wait(600)
        self.assertEqual(self.phone_sees().queue, 1)
        self.finish()

    def test_the_phone_changes_every_setting(self):
        h = self.session(songs=3, seconds=30)
        self.press_order(0)
        self.play_pause()
        self.until_heard(h)
        for quality, words in ((31, 'Steady (31)'), (39, 'Good (39)'), (53, 'Best (53)'), (39, 'Good (39)')):
            now = self.phone_sets(self.QUALITY, quality)
            self.assertEqual((now.quality, now.agreed), (quality, (quality, False)))
            self.band_says(SOUND, words)
            self.wait(400)
            self.assertEqual(h.heard[-1][1], quality) if isinstance(h.heard[-1][1], int) else None
        self.assertTrue(self.phone_sets(self.JOINT, 1).joint)
        self.band_says(SOUND, 'On next time')
        self.assertFalse(self.phone_sets(self.JOINT, 0).joint)
        self.band_says(SOUND, 'Off')
        self.phone_sets(self.JOINT, 1)
        for reserve, words in ((1000, '1 s'), (500, '0.5 s'), (0, '0 s'), (500, '0.5 s'), (0, '0 s')):
            self.assertEqual(self.phone_sets(self.KEPT_READY, reserve).reserve, reserve)
            self.band_says(SOUND, words)
        for minutes, words in ((30, '30 min'), (90, '90 min'), (0, 'Off'), (15, '15 min')):
            self.assertEqual(self.phone_sets(self.SLEEP, minutes).sleep, minutes)
            self.band_says(TIME, words)
        for volume in (0, 127, 64, 1):
            self.phone_sets(self.VOLUME, volume)
            self.wait(400)
            self.assertEqual((h.volume, self.phone_sees().volume), (volume, volume))
            self.band_says(SOUND, f'{-(-volume * 100 // 127)}%')
        for which, order in ((0, 3), (1, 1), (2, 2), (3, 3), (4, 1)):
            self.assertEqual(self.phone_sets(self.ORDER, order, which).orders[which], order)
        for name, icon in zip((None, *LISTS), ('Shuffle', 'Repeat all', 'Repeat one', 'Shuffle', 'Repeat all')):
            self.open_list(name) if name else self.go(LIBRARY)
            self.assertEqual(self.order_of(), icon, name)
        # The library plays, so its order is the one on the player.
        self.go(PLAYER)
        self.assertEqual(self.order_of(), 'Shuffle')
        # All of it is there after a restart, but the sleep timer.
        self.restart()
        now = self.phone_sees()
        self.assertEqual(
            (now.quality, now.joint, now.reserve, now.sleep, now.orders), (39, True, 0, 0, [3, 1, 2, 3, 1])
        )
        self.finish()

    def test_the_sleep_timer_of_the_phone_ends_the_music(self):
        h = self.session(songs=2, seconds=30)
        self.phone_sets(self.ORDER, 1)
        self.play_pause()
        self.until_heard(h)
        self.phone_sets(self.SLEEP, 15)
        self.hide_app()
        self.wait(1000)
        self.assertEqual((self.phone_sees().sleep, h.stream), (15, 'playing'))
        self.now += 899000 - 1000
        self.wait(4000)
        self.assertEqual(self.phone_sees().sleep, 0)
        self.assertNotEqual(h.stream, 'playing')
        self.assertFalse(self.phone_sees().plays)
        self.finish()

    def test_what_no_player_has_is_refused(self):
        self.session(songs=1)
        before = self.phone_sees()
        for what, which, value in (
            (0, 0, 0), (1, 0, 128), (2, 0, 40), (4, 0, 100), (5, 5, 0), (5, 0, 4), (6, 0, 20), (7, 0, 0)
        ):
            a = self.ask(0x20, what, which, struct.pack('<I', value))
            self.assertEqual(self.refusal(a), NOT_UNDERSTOOD, f'{what} {which} {value}')
        for message in (
            b'\x05\1\4\0\0\0', b'\x21\1\4\1\0\0', b'\x21\1\0\3\0\0', b'\x22\1\7\0' + bytes(6), b'\x22\1\3\0\1',
            b'\x20\1\1\0\1', b'\x23\1\0\0', b'\x06\1\0\0'
        ):
            self.assertEqual(self.refusal(self.ask_player(message)), NOT_UNDERSTOOD, message)
        self.assertEqual(vars(self.phone_sees()), vars(before) | dict(link=self.phone_sees().link))
        self.finish()

    def test_volume_needs_headphones(self):
        self.tones()
        self.start_app()
        self.assertIsNone(self.phone_sees().volume)
        a = self.ask(0x20, self.VOLUME, 0, struct.pack('<I', 50))
        self.assertEqual(self.refusal(a), NO_HEADPHONES)
        self.finish()
        # Connected, but they let nobody else set it.
        self.setUp()
        h = self.session(Headphones(control=False))
        self.assertEqual(self.phone_sees().link.connection, 'connected')
        a = self.ask(0x20, self.VOLUME, 0, struct.pack('<I', 50))
        self.assertEqual(self.refusal(a), NO_HEADPHONES)
        self.finish()

    # --- before anybody has opened the app
    def test_the_first_question_starts_the_player(self):
        """After a restart of the band, with the screen off. Nobody is called, and nothing plays."""
        h = self.session(songs=3, seconds=30)
        self.like('Tone 2', 'List 1')
        self.phone_sets(self.QUALITY, 39)
        self.phone_sets(self.ORDER, 2, 2)
        self.hide_app()
        kept = dict(self.files)
        for first in (
            lambda: self.assertEqual(self.phone_sees().quality, 39),
            lambda: self.assertEqual(self.phone_lists()[0][0][:2], ('AirPods Pro', 'paired last')),
            lambda: self.assertEqual(self.playlist(1), [self.keys()['Tone 2']]),
            lambda: self.phone_sets(self.QUALITY, 31),
            lambda: self.assertIsNone(self.refusal(self.phone_edits(3, self.PUT_IN, [self.keys()['Tone 3']]))),
            lambda: self.phone_wishes(self.CONNECT, AIRPODS)
        ):
            self.setUp()
            self.files = dict(kept)
            h = Headphones(paired=True)
            h.clock = lambda: self.now
            self.found = [(AIRPODS, h)]
            self.assertEqual(self.call('canopus_mod_activate', CTX), 0)
            self.sent.clear()
            first()
            self.assertEqual([c for c, _, _ in self.sent if c in (30, 89, 90)], [])
            self.wait(4000)
            now = self.phone_sees()
            self.assertEqual((now.orders, now.plays, h.stream == 'playing'), ([0, 0, 2, 0, 0], False, False))
            # Then the wearer opens it. Everything is there, and Play is enough.
            self.show_app()
            self.assertTrue(self.says('Tone 1', 'Tone 3'), self.show())
            self.play_pause()
            self.until_heard(h)
            self.finish()

    def test_a_player_that_cannot_start_says_why(self):
        """Another player has the band's Bluetooth."""
        self.tones()
        self.assertEqual(self.call('canopus_mod_activate', CTX), 0)
        nobody = self.w(0x200D6200)
        self.w(0x200D6200, CB | 1)
        for ask in (
            lambda: self.ask(3), lambda: self.ask(4), lambda: self.ask(5, 0, 0, bytes(2)),
            lambda: self.ask(0x20, self.QUALITY, 0, struct.pack('<I', 39)),
            lambda: self.phone_edits(0, self.PUT_IN, [5]), lambda: self.ask(0x22, self.SEARCH, 0, bytes(6))
        ):
            self.assertEqual(self.refusal(ask()), OTHER_PLAYER)
        self.assertEqual((self.sent, self.w(0x200D6200)), ([], CB | 1))
        # The songs could be managed all the time, and as soon as the other one is gone, the rest as well.
        self.assertEqual([t for t, _, _ in self.marks()], ['Tone 1', 'Tone 2', 'Tone 3'])
        self.w(0x200D6200, nobody)
        self.assertEqual(self.phone_sees().quality, 53)
        self.finish()

    def test_nothing_is_changed_while_everything_is_deleted(self):
        self.session(songs=3)
        self.go(INFO)
        self.press('Delete all')
        self.assertEqual(self.phone_sees().quality, 53, 'one tap does nothing yet')
        self.wait(5000)
        self.delete_all()
        for _ in range(3):
            for a in (
                self.ask(3), self.ask(4), self.phone_edits(0, self.PUT_IN, [5]),
                self.ask(0x20, self.QUALITY, 0, struct.pack('<I', 39))
            ):
                self.assertEqual(self.refusal(a), LEAVING)
            self.wait(1500)
        self.until(lambda: self.says('All deleted'), 9000, 'the end')
        self.assertEqual(self.refusal(self.ask(3)), LEAVING)
        self.assertEqual([n for n in self.files if not n.startswith(MARKET)], [])
        self.finish()

    # --- playlists
    def test_the_phone_fills_and_sorts_a_playlist(self):
        self.session(songs=6, seconds=30)
        k = self.keys()
        tone = lambda *numbers: [k[f'Tone {n}'] for n in numbers]
        self.assertEqual([self.playlist(n) for n in range(4)], [[]] * 4)
        edition = self.phone_sees().edition
        a = self.phone_edits(1, self.PUT_IN, tone(5, 2, 4))
        self.assertEqual(self.playlist(1, a), tone(5, 2, 4), 'the answer has the new list')
        self.assertNotEqual(self.phone_sees().edition, edition)
        self.assertEqual(self.titles('List 1'), ['Tone 5', 'Tone 2', 'Tone 4'])
        # Songs that are there stay where they are; asking twice changes nothing.
        for _ in range(2):
            a = self.phone_edits(1, self.PUT_IN, tone(2, 1, 5, 6))
            self.assertEqual(self.playlist(1, a), tone(5, 2, 4, 1, 6))
        for _ in range(2):
            self.assertEqual(self.playlist(1, self.phone_edits(1, self.MOVE, tone(6), 1)), tone(5, 6, 2, 4, 1))
        for _ in range(2):
            a = self.phone_edits(1, self.TAKE_OUT, tone(2, 5, 3))
            self.assertEqual(self.playlist(1, a), tone(6, 4, 1))
        self.assertEqual(self.titles('List 1'), ['Tone 6', 'Tone 4', 'Tone 1'])
        self.go(LIBRARY)
        self.assertIn('3', self.texts())
        # What the wearer does is there as well, and everything outlives a restart.
        edition = self.phone_sees().edition
        self.like('Tone 3', 'Liked', 'List 1')
        self.assertNotEqual(self.phone_sees().edition, edition)
        self.assertEqual((self.playlist(0), self.playlist(1)), (tone(3), tone(6, 4, 1, 3)))
        self.assertEqual([self.playlist(2), self.playlist(3)], [[], []])
        self.restart()
        self.assertEqual((self.playlist(0), self.playlist(1)), (tone(3), tone(6, 4, 1, 3)))
        self.assertEqual(self.titles('List 1'), ['Tone 6', 'Tone 4', 'Tone 1', 'Tone 3'])
        self.finish()

    def test_a_playlist_with_many_songs(self):
        """More than one message holds, and as many as the player takes."""
        self.session(songs=2)
        k = self.keys()
        self.phone_edits(2, self.PUT_IN, [k['Tone 2']])
        others = list(range(1000, 1255))  # songs that are not on the band now
        for at in range(0, 255, 58):
            self.assertIsNone(self.refusal(self.phone_edits(2, self.PUT_IN, others[at:at + 58])))
        self.assertEqual(self.playlist(2), [k['Tone 2'], *others])
        self.assertEqual(self.titles('List 2'), ['Tone 2'])
        # Now it is full. What is in it already is no reason to complain.
        self.assertIsNone(self.refusal(self.phone_edits(2, self.PUT_IN, [1003, k['Tone 2']])))
        self.assertEqual(self.refusal(self.phone_edits(2, self.PUT_IN, [1003, k['Tone 1']])), FULL)
        self.assertEqual(self.refusal(self.phone_edits(2, self.PUT_IN, [7, 1003])), FULL)
        self.phone_edits(2, self.TAKE_OUT, [1000, 1100])
        # As many of them as there is room for.
        self.assertEqual(self.refusal(self.phone_edits(2, self.PUT_IN, [7, 8, k['Tone 1']])), FULL)
        have = self.playlist(2)
        self.assertEqual((len(have), have[-2:]), (256, [7, 8]))
        self.assertEqual(self.playlist(2, self.phone_edits(2, self.MOVE, [8], 0))[:2], [8, k['Tone 2']])
        self.finish()

    def test_the_playlist_that_plays_is_changed(self):
        """The song goes on without a break, and what follows comes from the list as it is now."""
        h = self.session(songs=6, seconds=8)
        k = self.keys()
        self.phone_edits(0, self.PUT_IN, [k['Tone 2'], k['Tone 3'], k['Tone 4']])
        self.open_list('Liked')
        self.press('Tone 2')
        self.until_heard(h)
        since = len(h.heard)
        self.played.clear()
        self.phone_edits(0, self.TAKE_OUT, [k['Tone 3']])
        self.phone_edits(0, self.PUT_IN, [k['Tone 5'], k['Tone 6']])
        self.phone_edits(0, self.MOVE, [k['Tone 6']], 1)
        self.is_playing('Tone 2')
        self.assertEqual(self.titles('Liked'), ['Tone 2', 'Tone 6', 'Tone 4', 'Tone 5'])
        self.until(lambda: len(self.names()) == 3, 40000, 'the others')
        self.assertEqual(self.names(), [6, 4, 5])
        self.assertLess(self.longest_pause(h, since - 1), 60)
        # In front of the song that plays, too: back from there is the new one.
        self.phone_edits(0, self.PUT_IN, [k['Tone 1']])
        self.phone_edits(0, self.MOVE, [k['Tone 1']], 3)
        self.is_playing('Tone 5')
        self.press('/previous.bin')
        self.until_heard(h)
        self.is_playing('Tone 1')
        self.finish()

    def test_the_song_that_plays_is_taken_out_of_its_playlist(self):
        """Music goes on with the next song at once, silence stays silence. With every play order."""
        for order in range(4):
            for doing in ('plays', 'is paused'):
                with self.subTest(order=order, doing=doing):
                    self.setUp()
                    h = self.session(songs=6, seconds=30)
                    k = self.keys()
                    tones = [3, 1, 5, 4]
                    self.phone_edits(1, self.PUT_IN, [k[f'Tone {n}'] for n in tones])
                    self.phone_sets(self.ORDER, order, 2)
                    self.open_list('List 1')
                    self.press('Tone 1')
                    self.until_heard(h, 200)
                    if doing == 'is paused':
                        self.play_pause()
                        self.wait(1500)
                    self.hide_app()
                    self.played.clear()
                    self.phone_edits(1, self.TAKE_OUT, [k['Tone 1']])
                    if doing == 'plays':
                        self.until_heard(h, ms=1500)
                        now = self.names()[-1]
                    else:
                        self.quiet(h, doing, 2500)
                        self.assertEqual(self.names(), [])
                    self.show_app(PLAYER)
                    if doing == 'is paused':
                        self.assertTrue(self.says('0:00') and not self.says('Playing'), self.show())
                        self.play_pause()
                        self.until_heard(h)
                        now = self.names()[-1]
                    self.is_playing(f'Tone {now}')
                    self.assertIn(now, (3, 5, 4) if order == 3 else (5,))
                    # Two at once, this one among them.
                    others = [n for n in (3, 5, 4) if n != now]
                    self.phone_edits(1, self.TAKE_OUT, [k[f'Tone {now}'], k[f'Tone {others[0]}']])
                    self.until_heard(h, ms=1500)
                    self.is_playing(f'Tone {others[1]}')
                    self.assertEqual(self.titles('List 1'), [f'Tone {others[1]}'])
                    self.phone_edits(1, self.TAKE_OUT, [k[f'Tone {others[1]}']])
                    self.wait(1000)
                    self.quiet(h, 'after the last one', 2000)
                    self.go(PLAYER)
                    self.assertTrue(self.says(f'Tone {others[1]}', 'Library'), self.show())
                    self.finish()

    def test_a_playlist_changes_while_the_core_is_busy(self):
        """Then the player hears of it at the next look."""
        h = self.session(songs=4, seconds=30)
        k = self.keys()
        self.phone_edits(0, self.PUT_IN, [k['Tone 1'], k['Tone 2'], k['Tone 3']])
        self.open_list('Liked')
        self.press('Tone 1')
        self.until_heard(h)
        self.hold(2000)
        self.phone_edits(0, self.TAKE_OUT, [k['Tone 1'], k['Tone 2']])
        self.wait(3500)
        self.until_heard(h)
        self.is_playing('Tone 3')
        self.finish()

    def a_playlist_that_changes_all_the_time(self, seed, order, steps=30):
        """Random changes from the phone and by hand. What plays is always in the list, a song that stays in
        it is never interrupted, and the next one comes from the list as it is then.
        """
        r = random.Random(seed)
        self.leave_out_the_sound()
        h = self.session(songs=8, seconds=8)
        k = self.keys()
        number = {key: int(title[5:]) for title, key in k.items()}
        inside = r.sample(list(k.values()), 4)
        self.phone_edits(0, self.PUT_IN, inside)
        self.phone_sets(self.ORDER, order, 1)
        self.open_list('Liked')
        self.press(f'Tone {number[inside[0]]}')
        self.until_heard(h)
        taken = 0
        for step in range(steps):
            plays, since = self.names()[-1], len(h.heard)
            others = [x for x in k.values() if x not in inside]
            what = r.randrange(5)
            if what == 0 and len(inside) > 1:
                out = r.sample(inside, r.randrange(1, len(inside)))
                self.phone_edits(0, self.TAKE_OUT, out)
                inside = [x for x in inside if x not in out]
            elif what == 1 and others:
                new = r.sample(others, r.randrange(1, min(3, len(others)) + 1))
                self.phone_edits(0, self.PUT_IN, new)
                inside += new
            elif what == 2:
                x, to = r.choice(inside), r.randrange(len(inside))
                self.phone_edits(0, self.MOVE, [x], to)
                inside.remove(x)
                inside.insert(to, x)
            elif what == 3 and len(inside) > 1:
                self.go(PLAYER)
                if self.shows('heart.bin'):
                    self.press('/heart.bin')
                inside = self.playlist(0)
            self.assertEqual(self.playlist(0), inside)
            self.wait(r.choice((20, 300, 1000, 3000)))
            self.until_heard(h, ms=2000)
            now = self.names()[-1]
            self.assertIn(now, [number[x] for x in inside], f'step {step}')
            taken += now != plays
            if now == plays and order == 1:
                self.assertLess(self.longest_pause(h, since - 1), 90, f'step {step}')
        self.assertGreater(taken, 3, 'hardly anything happened')
        self.finish()

    def test_a_playlist_that_changes_all_the_time_1(self):
        self.a_playlist_that_changes_all_the_time(1, 1)

    def test_a_playlist_that_changes_all_the_time_2(self):
        self.a_playlist_that_changes_all_the_time(2, 3)

    def test_a_playlist_that_changes_all_the_time_3(self):
        self.a_playlist_that_changes_all_the_time(3, 1)

    def test_a_playlist_that_changes_all_the_time_4(self):
        self.a_playlist_that_changes_all_the_time(4, 3)

    def test_a_tap_never_hits_what_came_in_its_place(self):
        """The list changes under the finger. The page that is still shown does not play another song."""
        h = self.session(songs=5, seconds=30)
        k = self.keys()
        self.phone_edits(0, self.PUT_IN, [k['Tone 2'], k['Tone 3'], k['Tone 4']])
        self.open_list('Liked')
        second = next(i[2] for i in self.items if i[2] and i[2] >> 24 == 12 and i[2] & 0xFFFFFF == 1)
        self.phone_edits(0, self.TAKE_OUT, [k['Tone 2']])
        page = self.page
        self.tap(second)
        self.wait(1000)
        self.assertEqual((self.page, self.phone_sees().plays), (page, False))
        self.press('Tone 4')
        self.until_heard(h)
        self.is_playing('Tone 4')
        self.finish()

    def test_the_storage_cannot_be_written(self):
        self.session(songs=3)
        k = self.keys()
        self.phone_edits(0, self.PUT_IN, [k['Tone 1']])
        self.no_writing = True
        a = self.phone_edits(0, self.PUT_IN, [k['Tone 2']])
        self.no_writing = False
        self.assertEqual(self.refusal(a), (5, 5))
        # The next change writes both.
        self.assertIsNone(self.refusal(self.phone_edits(0, self.PUT_IN, [k['Tone 3']])))
        self.restart()
        self.assertEqual(self.playlist(0), [k['Tone 1'], k['Tone 2'], k['Tone 3']])
        self.finish()

    # --- headphones
    def two_more(self):
        """The band is paired with two other ones, a phone and a watch strap without a name."""
        self.also_paired = (
            (HOME, 0x240404, b'Home'), (bytes.fromhex('0A0B0C0D0E03'), 0x7A020C, b'Somebody\'s phone'),
            (WORK, 0, 'Büro'.encode()), (bytes.fromhex('0A0B0C0D0E04'), 0, b'')
        )

    def test_the_phone_sees_the_headphones(self):
        self.two_more()
        h = self.session()
        usual = [('AirPods Pro', 'paired last active'), ('Büro', 'paired'), ('Home', 'paired')]
        self.wait(10001)
        seen, link = self.phone_lists()
        self.assertEqual([x[:2] for x in seen], usual)
        self.assertEqual([x[3] for x in seen], [AIRPODS, WORK, HOME])
        self.assertEqual(link.connection, 'connected')
        # The band is not asked every time.
        asked = self.asked_band
        [(self.phone_lists(), self.wait(500)) for _ in range(10)]
        self.assertEqual(self.asked_band, asked)
        [(self.phone_lists(), self.wait(500)) for _ in range(20)]
        self.assertEqual(self.asked_band, asked + 1)
        seen, link = self.phone_wishes(self.DISCONNECT)
        self.until_link('away')
        seen, link = self.phone_lists()
        self.assertEqual([x[:2] for x in seen], [('AirPods Pro', 'paired last'), *usual[1:]])
        self.finish()

    def test_connected_headphones_are_never_new(self):
        """Even if the band leaves them out of its list, here because they have the address of its phone."""
        self.uc.mem_write(0x2009CD42, AIRPODS)
        self.session()
        seen, link = self.phone_lists()
        self.assertEqual(([x[:2] for x in seen], link.connection), ([('AirPods Pro', 'paired last active')], 'connected'))
        self.phone_wishes(self.DISCONNECT)
        self.until_link('away')
        self.assertEqual([x[1] for x in self.phone_lists()[0]], ['last'])
        self.finish()

    def test_the_phone_connects_and_disconnects(self):
        h = self.session(songs=2, seconds=30)
        self.phone_wishes(self.DISCONNECT)
        self.until_link('away')
        self.band_says(BLUETOOTH, 'Reconnect')
        self.sent.clear()
        seen, link = self.phone_wishes(self.CONNECT, AIRPODS)
        self.assertEqual((seen[0][1], link.connection), ('paired last active', 'connecting'))
        # A second click does no harm.
        self.phone_wishes(self.CONNECT, AIRPODS)
        self.until_link('connected')
        self.band_says(BLUETOOTH, 'Connected')
        self.assertEqual([c for c, _, _ in self.sent if c in (30, 89, 90)], [], 'nobody pairs anew')
        self.play_pause()
        self.until_heard(h)
        # In the middle of the music.
        self.phone_wishes(self.DISCONNECT)
        self.until_link('away')
        self.assertFalse(self.phone_sees().plays)
        self.finish()

    def test_the_phone_searches_and_pairs(self):
        """With the screen off all the time."""
        self.tones(2, 30)
        h = Headphones()
        h.clock = lambda: self.now
        self.found = [(AIRPODS, h)]
        self.assertEqual(self.call('canopus_mod_activate', CTX), 0)
        seen, link = self.phone_lists()
        self.assertEqual((seen, link.connection, link.searching), ([], 'away', False))
        seen, link = self.phone_wishes(self.SEARCH)
        self.assertEqual((seen, link.searching), ([], True))
        self.wait(1000)
        seen, link = self.phone_lists()
        self.assertEqual([x[:3] for x in seen], [('AirPods Pro', '', -50)])
        seen, link = self.phone_wishes(self.CONNECT, seen[0][3])
        self.assertEqual(link.connection, 'connecting')
        self.until_link('connected')
        self.assertTrue(h.paired)
        seen, link = self.phone_lists()
        self.assertEqual([x[:2] for x in seen], [('AirPods Pro', 'paired last active')])
        self.show_app()
        self.play_pause()
        self.until_heard(h)
        # Stopping a search, and a search that nobody stops.
        self.phone_wishes(self.DISCONNECT)
        self.until_link('away')
        self.assertTrue(self.phone_wishes(self.SEARCH)[1].searching)
        self.wait(700)
        self.phone_wishes(self.STOP_SEARCH)
        self.wait(700)
        self.assertFalse(self.phone_sees().link.searching)
        self.finish()

    def test_headphones_that_do_not_answer(self):
        h = self.session()
        self.phone_wishes(self.DISCONNECT)
        self.until_link('away')
        h.answer = False
        self.phone_wishes(self.CONNECT, AIRPODS)
        link = self.until_link('failed', 60000)
        self.assertNotEqual(link.trouble, 0)
        # They come back, and the next click has forgotten what was wrong.
        h.answer = True
        self.assertEqual(self.phone_wishes(self.CONNECT, AIRPODS)[1].trouble, 0)
        self.until_link('connected', 30000)
        self.finish()

    def test_pairing_is_removed(self):
        self.two_more()
        h = self.session()
        self.wait(10001)
        self.phone_lists()
        unpaired = lambda: [p[:6] for c, p, _ in self.sent if c == 90]
        self.sent.clear()
        # Others while these are connected; but not these.
        seen, _ = self.phone_wishes(self.UNPAIR, HOME)
        self.assertEqual([x[0] for x in seen], ['AirPods Pro', 'Büro'])
        self.assertEqual(self.refusal(self.ask(0x22, self.UNPAIR, 0, AIRPODS)), BUSY)
        self.assertEqual(unpaired(), [HOME])
        self.assertTrue(h.paired)
        self.phone_wishes(self.DISCONNECT)
        self.until_link('away')
        # Those that Play calls: the ones paired before take their place, also after a restart. A search had
        # found them, so the phone can pair with them again at once.
        seen, _ = self.phone_wishes(self.UNPAIR, AIRPODS)
        left = [('Büro', 'paired last'), ('AirPods Pro', '')]
        self.assertEqual([x[:2] for x in seen], left)
        self.wait(500)
        self.assertFalse(h.paired)
        self.band_says(BLUETOOTH, 'Büro', 'Reconnect')
        self.assertNotIn(AIRPODS, self.files[VOLUMES])
        self.wait(11000)
        self.assertEqual([x[:2] for x in self.phone_lists()[0]], left)
        others = self.also_paired
        self.hide_app()
        kept = dict(self.files)
        self.setUp()
        self.files, self.also_paired = kept, others
        self.start_app()
        self.assertEqual([x[:2] for x in self.phone_lists()[0]], [('Büro', 'paired last')])
        # And the last ones: then nobody is left, and it stays that way.
        seen, _ = self.phone_wishes(self.UNPAIR, WORK)
        self.assertEqual(seen, [])
        self.assertNotIn(PEER, self.files)
        self.wait(500)
        self.band_says(BLUETOOTH, 'Search')
        self.assertFalse(self.says('Reconnect'), self.show())
        kept, others = dict(self.files), self.also_paired
        self.setUp()
        self.files, self.also_paired = kept, others
        self.start_app()
        self.wait(1000)
        self.assertEqual(self.phone_lists()[0], [])
        self.finish()

    def test_pairing_again(self):
        """The headphones have forgotten the band."""
        h = self.session()
        self.phone_wishes(self.DISCONNECT)
        self.until_link('away')
        self.sent.clear()
        self.phone_wishes(self.PAIR_AGAIN)
        self.until_link('connected')
        self.assertEqual([c for c, _, _ in self.sent if c in (89, 90)], [90, 89])
        self.finish()

    def test_bluetooth_is_off(self):
        self.real_owner()
        h = self.session()
        self.switch_off()
        self.wait(1000)
        now = self.phone_sees()
        self.assertEqual((now.link.connection, now.volume, now.agreed), ('off', None, None))
        seen, _ = self.phone_lists()
        self.assertEqual([x[:2] for x in seen], [('AirPods Pro', 'paired last')])
        self.phone_sets(self.QUALITY, 31)
        self.switch_on()
        self.until_link('away')
        self.finish()

    def test_the_phone_asks_after_the_battery_saver(self):
        """Nobody has opened a page on the band since."""
        self.real_owner()
        h = self.session()
        self.hide_app()
        self.battery_saver(same=True)
        self.until_link('away')
        self.wait(500)
        self.phone_wishes(self.CONNECT, AIRPODS)
        self.until_link('connected')
        self.show_app(PLAYER)
        self.play_pause()
        self.until_heard(h)
        self.finish()

    # --- beside the music
    def test_looking_and_changing_cost_the_music_nothing(self):
        for screen in (True, False):
            self.setUp()
            h = self.session(songs=6, seconds=30)
            k = self.keys()
            self.play_pause()
            self.until_heard(h, 200)
            screen or self.hide_app()
            since = len(h.heard)
            for n in range(40):
                self.phone_sees()
                n % 4 or self.phone_lists()
                n % 7 or self.phone_sets(self.VOLUME, 40 + n)
                n % 5 or self.phone_edits(n % 4, self.PUT_IN, [k[f'Tone {n % 6 + 1}']])
                n % 9 or self.phone_sets(self.ORDER, n % 4, n % 5)
                self.wait(300)
            self.assertLess(self.longest_pause(h, since - 1), 60, f'screen on: {screen}')
            self.finish()

    def test_somebody_has_the_core(self):
        """The Bluetooth task is in the middle of something. The phone waits for a moment, or asks again."""
        self.session(songs=3)
        for ms in (5, 40, 100):
            self.hold(ms)
            self.assertEqual(self.phone_sees().quality, 53)
            self.hold(ms)
            self.assertEqual(self.phone_sets(self.ORDER, 2, 1).orders[1], 2)
        self.hold(4000)
        self.assertEqual(self.refusal(self.ask(3)), BUSY)
        self.assertEqual(self.refusal(self.ask(0x20, self.ORDER, 1, struct.pack('<I', 1))), BUSY)
        self.wait(5000)
        self.assertEqual(self.phone_sees().orders[1], 2)
        self.finish()

    def test_while_a_song_comes_from_the_phone(self):
        """The plugin sends a song and changes settings at the same time. Neither disturbs the other, and the
        pace that the song needs to know is not lost in an answer about something else.
        """
        h = self.session(songs=2, seconds=30)
        k = self.keys()
        seen = []

        def meanwhile(piece):
            if piece % 20 == 0:
                seen.append(self.phone_sees().plays)
                self.phone_edits(0, self.PUT_IN, [k[f'Tone {piece // 20 % 2 + 1}']])
                self.phone_lists()
            piece == 60 and self.play_pause()

        self.send_song('Direct 1', meanwhile)
        self.assertEqual({False, True}, set(seen))
        self.assertEqual(sorted(self.playlist(0)), sorted(k.values()))
        self.assertIn('Direct 1', self.keys())
        self.until_heard(h)
        self.finish()


def load_tests(loader, tests, pattern):
    return unittest.TestSuite(Remote(n) for n in sorted(vars(Remote)) if n.startswith('test_'))


if __name__ == '__main__':
    if len(sys.argv) > 1:
        unittest.main()
    from concurrent.futures import ThreadPoolExecutor
    for hertz in (300, 400, 500, 600, 700, 800):
        for seconds in (3, 8, 30):
            tone(hertz, seconds)
    names = [n for n in sorted(vars(Remote)) if n.startswith('test_')]

    def run(n):
        t = time.monotonic()
        r = subprocess.run([sys.executable, __file__, 'Remote.' + n], capture_output=True, text=True)
        return n, r, time.monotonic() - t

    with ThreadPoolExecutor(
        int(os.environ.get('BENCH_JOBS') or max(2, (os.cpu_count() or 2) * 9 // 16))
    ) as pool:
        results = list(pool.map(run, names))
    for n, r, t in results:
        print(f'{"ok  " if r.returncode == 0 else "FAIL"} {n[5:].replace("_", " ")} ({t:.0f} s)')
        r.returncode and print(r.stderr[-2500:])
    sys.exit(any(r.returncode for _, r, _ in results))
