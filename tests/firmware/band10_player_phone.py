#!/usr/bin/env python3
"""Songs are deleted from the phone, with the plugin for AstroBox, while the player does anything it can do.

Same machine as the other scenarios: the packaged module and the band's own firmware code. The phone's messages go in
the way the Supervisor hands them over, and the answers are read as the plugin reads them. The random sessions of
band10_player_lists.py delete songs this way, too.

usage: band10_player_phone.py; environment as for band10_player_bench.py
"""
import os, struct, subprocess, sys, time, unittest, zlib
from pathlib import Path

sys.path.insert(0, os.environ.get('BAND10_TESTS') or str(Path(__file__).resolve().parent))
from band10_player_lists import *
from band10_player_lists import Lists, Keeper


class Phone(Lists):
    no_writing = False

    def f_write(self):
        return -1 & 0xFFFFFFFF if self.no_writing else super().f_write()

    def music_files(self, folder=PACK):
        return sorted(int(n[-7:-4]) for n in self.files if n.startswith(folder + '/s') and n[-7:-4].isdigit())

    def is_playing(self, title):
        self.go(PLAYER)
        self.assertTrue(self.says(title, 'Playing'), self.show())

    # --- while music plays
    def test_the_song_that_plays_and_others(self):
        h = self.session(songs=6, seconds=30)
        self.go(LIBRARY)
        self.press('Tone 2')
        self.until_heard(h, 200)
        since = len(h.heard)
        self.delete_by_phone('Tone 2', 'Tone 3', 'Tone 5')
        self.wait(3000)
        self.is_playing('Tone 4')
        self.assertEqual(self.titles(LIBRARY), ['Tone 1', 'Tone 4', 'Tone 6'])
        self.assertEqual(self.music_files(), [1, 4, 6])
        self.assertLess(self.longest_pause(h, since - 1), 2000, 'the next song comes late')
        self.go(PLAYER)
        self.press('/next.bin')
        self.until_heard(h)
        self.is_playing('Tone 6')
        self.press('/previous.bin')
        self.press('/previous.bin')
        self.wait(1500)
        self.plays(h, 'afterwards', 1500)
        self.finish()

    def test_other_songs_cost_the_music_nothing(self):
        for screen in (True, False):
            self.setUp()
            h = self.session(songs=6, seconds=30)
            self.go(LIBRARY)
            self.press('Tone 3')
            self.until_heard(h, 200)
            screen or self.hide_app()
            since = len(h.heard)
            self.delete_by_phone('Tone 1', 'Tone 2', 'Tone 6')
            self.assertEqual(self.asked_times, 1)
            self.wait(4000)
            self.assertLess(self.longest_pause(h, since - 1), 60, f'screen on: {screen}')
            screen or self.show_app()
            self.is_playing('Tone 3')
            self.assertEqual(self.music_files(), [3, 4, 5])
            self.press('/next.bin')
            self.until_heard(h)
            self.is_playing('Tone 4')
            self.finish()

    def test_the_song_that_was_opened_ahead(self):
        """The next song is opened before this one ends. If it is deleted then, the one after it has to
        follow, and without a hole.
        """
        for wait in (0, 40, 400):
            self.setUp()
            h = self.session(songs=4, seconds=3)
            self.play_pause()
            self.until(lambda: self.opened[-1].endswith('s002.bin'), 6000, 'the next song is opened')
            self.wait(wait)
            early = self.file_number() == 1
            since = len(h.heard)
            self.delete_by_phone('Tone 2')
            self.until(lambda: self.file_number() == 3, 4000, 'the song after it')
            self.wait(1000)
            self.assertTrue(early, 'too late to tell')
            self.assertNotIn(2, self.names())
            self.assertLess(self.longest_pause(h, since - 1), 400, f'{wait} ms')
            self.assertEqual(self.music_files(), [1, 3, 4])
            self.is_playing('Tone 3')
            self.finish()

    def many(self, slow):
        """One song to hear, and 30 more in another pack."""
        self.setUp()
        self.install(
            730418299,
            pack([(f'Other {i}', 'Someone', tone(900, 30)[:900000 + 3000 * i]) for i in range(1, 31)])
        )
        h = self.session(songs=3, seconds=30)
        self.slow = slow
        return h

    def turn_to(self, title):
        """The local songs, at the page with this one."""
        self.go(LIBRARY)
        first = lambda: min(i[2] & 0xFFFFFF for i in self.items if i[2] and i[2] >> 24 == 12)
        pages = lambda: sorted(i[2] for i in self.items if i[2] and i[2] >> 24 == 13)
        while any(p & 0xFFFFFF < first() for p in pages()):
            self.tap(pages()[0])
        while title not in self.texts():
            later = [p for p in pages() if p & 0xFFFFFF > first()]
            self.assertTrue(later, f'{title} is not in the list')
            self.tap(later[0])

    def in_portions(self, titles, slow):
        """Deletes them as the plugin does; returns how long the page's task was busy with each message."""
        marks = [m for t, m, _ in self.marks() if t in titles]
        busy, left = [], len(marks)
        while left:
            begun = self.now
            status, now, _ = self.ask_to_delete(marks)
            self.assertEqual(status, 0)
            busy.append(self.now - begun)
            self.assertLess(now, left, 'no progress')
            left = now
            self.wait(60)
        # letting go, the portion, its last song, the playlists
        self.assertLess(max(busy), 320 + 250 + 2 * slow + 4 * slow, 'the page stands still')
        return busy

    def test_many_songs_while_another_one_plays(self):
        """The flash takes its time. The music must not break off, and the page gets its turn again and again.
        """
        for slow in (0, 8, 40, 150):
            h = self.many(slow)
            self.go(LIBRARY)
            self.press('Other 1')
            self.go(PLAYER)
            [self.press('/next.bin') for _ in range(30)]
            self.until_heard(h, 300)
            self.is_playing('Tone 1')
            since = len(h.heard)
            busy = self.in_portions([f'Other {i}' for i in range(1, 31)], slow)
            self.wait(1500)
            self.assertLess(self.longest_pause(h, since - 1), 60, f'{slow} ms each, {len(busy)} messages')
            slow and self.assertGreater(len(busy), 1)
            self.is_playing('Tone 1')
            self.assertEqual(self.titles(LIBRARY), ['Tone 1', 'Tone 2', 'Tone 3'])
            self.assertEqual(self.music_files(f'{MARKET}/730418299'), [])
            self.finish()

    def test_many_songs_and_one_of_them_plays(self):
        """The music stops once and starts once, with the first song that stays. No other one is heard for a
        moment in between.
        """
        for slow, where in ((0, LIBRARY), (40, LIBRARY), (150, 'List 1')):
            h = self.many(slow)
            self.hide_app()
            self.show_app()
            if where != LIBRARY:
                [
                    (self.turn_to(t), self.press(t), self.wait(900), self.go(SONG), self.press('List 1'))
                    for t in ('Other 1', 'Other 2', 'Other 3', 'Tone 2')
                ]
            self.open_list(where) if where != LIBRARY else self.go(LIBRARY)
            self.press('Other 2')
            self.until_heard(h, 200)
            starts, played = self.starts(h), len(self.played)
            busy = self.in_portions([f'Other {i}' for i in range(1, 31)], slow)
            self.wait(2500)
            self.is_playing('Tone 2' if where != LIBRARY else 'Tone 1')
            self.assertEqual(self.starts(h) - starts, 1, f'{len(busy)} messages')
            self.assertEqual(
                {n.split('/')[-2] for n in self.played[played:]},
                {'730418301'},
                'a song that goes was started'
            )
            self.assertEqual(len(self.marks()), 3)
            self.plays(h, 'afterwards', 1500)
            self.finish()

    def test_somebody_taps_between_two_portions(self):
        """Play, Next or another song: what was tapped counts, and nothing is started over it."""
        for what in ('play', 'another song', 'play and pause'):
            h = self.many(40)
            self.go(LIBRARY)
            self.press('Other 2')
            self.until_heard(h, 200)
            marks = [m for t, m, _ in self.marks() if t.startswith('Other')]
            status, left, _ = self.ask_to_delete(marks)
            self.assertGreater(left, 0)
            self.wait(30)
            if what == 'another song':
                self.turn_to('Tone 3')
                self.press('Tone 3')
            else:
                self.play_pause()
                what == 'play' or (self.wait(200), self.play_pause())
            self.wait(80)
            self.delete_by_phone(*(t for t, _, _ in self.marks() if t.startswith('Other')), every=60)
            self.wait(3000)
            self.go(PLAYER)
            self.assertTrue(self.says('Tone 3' if what == 'another song' else 'Tone 1'), self.show())
            self.assertEqual(self.says('Playing'), what != 'play and pause', f'{what}: {self.show()}')
            self.assertEqual(len(self.marks()), 3)
            self.finish()

    def test_an_answer_gets_lost(self):
        """The plugin asks again after some seconds. The music has to go on in the end all the same."""
        for pause in (4900, 7000, 9000):
            h = self.many(40)
            self.go(LIBRARY)
            self.press('Other 2')
            self.until_heard(h, 200)
            marks = [m for t, m, _ in self.marks() if t.startswith('Other')]
            self.assertGreater(self.ask_to_delete(marks)[1], 0)
            self.wait(pause)
            self.in_portions([f'Other {i}' for i in range(1, 31)], 40)
            self.wait(2500)
            self.is_playing('Tone 1')
            self.assertEqual(len(self.marks()), 3)
            self.plays(h, f'{pause} ms', 1500)
            self.finish()

    def test_the_phone_never_asks_again(self):
        """AstroBox was closed, or the band is out of reach. What is still there comes back into the list, and
        the music goes on.
        """
        for screen in (True, False):
            h = self.many(40)
            self.turn_to('Tone 2')
            self.press('Tone 2')
            self.wait(900)
            self.go(SONG)
            self.press('List 1')
            self.go(LIBRARY)
            self.press('Other 2')
            self.until_heard(h, 200)
            screen or self.hide_app()
            marks = [m for t, m, _ in self.marks() if t.startswith('Other')]
            left = self.ask_to_delete(marks)[1]
            self.assertGreater(left, 5)
            self.quiet(h, 'until the phone asks again', 3000)
            self.wait(12000)
            self.plays(h, 'by itself', 1500)
            screen or self.show_app()
            self.is_playing('Tone 1')
            self.assertEqual(len(self.marks()), 3 + left)
            self.go(LIBRARY)
            self.assertTrue(self.says(f'{3 + left} songs'), self.show())
            self.slow = 0
            self.delete_by_phone(*{t for t, _, _ in self.marks() if t.startswith('Other')})
            self.wait(2500)
            self.is_playing('Tone 1')
            self.assertEqual(self.titles('List 1'), ['Tone 2'])
            self.finish()
        # stopped in the middle before anybody has opened the player
        self.setUp()
        self.tones(12, 3)
        self.found = [(AIRPODS, Headphones(paired=True))]
        self.assertEqual(self.call('canopus_mod_activate', CTX), 0)
        self.slow = 100
        left = self.ask_to_delete([m for t, m, _ in self.marks() if t != 'Tone 5'])[1]
        self.assertGreater(left, 0)
        self.slow = 0
        self.wait(13000)
        self.show_app()
        self.go(LIBRARY)
        self.assertTrue(self.says(f'{1 + left} songs'), self.show())
        self.finish()

    def test_a_player_at_rest_is_not_started(self):
        """The music was stopped by hand after the phone had silenced it, and later the phone asks for
        something else.
        """
        h = self.many(40)
        self.go(LIBRARY)
        self.press('Other 2')
        self.until_heard(h, 200)
        self.ask_to_delete([m for t, m, _ in self.marks() if t.startswith('Other')])
        self.wait(100)
        self.play_pause()
        self.wait(1500)
        self.play_pause()
        self.wait(1500)
        self.slow = 0
        self.delete_by_phone(*{t for t, _, _ in self.marks() if t.startswith('Other')})
        self.assertEqual(self.ask_to_delete([5])[:2], (0, 0))
        self.quiet(h, 'afterwards', 3000)
        self.wait(12000)
        self.quiet(h, 'much later', 2000)
        self.finish()

    def row(self, first, slow, after=2):
        """A short song, then 20 that will go, then some that stay."""
        self.setUp()
        songs = [
            ('Tone 1', 'Artist 1', tone(300, first)),
            *((f'Other {i}', 'Someone', tone(900, 30)[:300000 + 3000 * i]) for i in range(1, 21)),
            *((f'Tone {i + 1}', f'Artist {i + 1}', tone(300 + 100 * i, 30)) for i in range(1, 1 + after))
        ]
        self.install(730418301, pack(songs))
        h = Headphones()
        self.found = [(AIRPODS, h)]
        self.start_app()
        self.go(BLUETOOTH)
        self.press('Search')
        self.until(lambda: self.says('AirPods Pro'), 5000)
        self.press('AirPods Pro')
        self.until(lambda: self.says('Connected'), 15000)
        self.go(PLAYER)
        self.slow = slow
        return h

    def test_the_song_that_plays_ends_meanwhile(self):
        """It stays, but the ones behind it go. The first one that stays has to follow, and none of the others
        may start for a moment.
        """
        for slow, wait in ((150, 0), (150, 1200), (150, 1900), (40, 1500), (40, 1900), (0, 1900)):
            h = self.row(3, slow)
            self.play_pause()
            self.until_heard(h, 40)
            self.wait(wait)
            since = len(h.heard)
            early = self.file_number() == 1
            self.in_portions([f'Other {i}' for i in range(1, 21)], slow)
            self.assertTrue(early)
            self.until(lambda: self.file_number() == 22, 5000, 'the song that stays')
            self.wait(1500)
            self.assertEqual(self.names(), [1, 22], (slow, wait))
            self.assertLess(self.longest_pause(h, since - 1), 400, (slow, wait))
            self.is_playing('Tone 2')
            self.assertEqual(self.music_files(), [1, 22, 23])
            self.finish()
        h = self.row(3, 150, after=0)
        self.play_pause()
        self.until_heard(h, 40)
        self.in_portions([f'Other {i}' for i in range(1, 21)], 150)
        self.wait(4000)
        self.assertEqual(self.names(), [1])
        self.quiet(h, 'it was the last one', 1500)
        self.go(PLAYER)
        self.assertTrue(self.says('Tone 1') and not self.says('read'), self.show())
        self.finish()

    def test_next_is_tapped_meanwhile(self):
        for button in ('page', 'headphones'):
            h = self.row(30, 150)
            self.play_pause()
            self.until_heard(h, 200)
            marks = [m for t, m, _ in self.marks() if t.startswith('Other')]
            self.assertGreater(self.ask_to_delete(marks)[1], 0)
            self.wait(30)
            self.go(PLAYER)
            if button == 'page':
                self.press('/next.bin')
            else:
                self.button(0x4B)
            self.wait(40)
            self.in_portions([f'Other {i}' for i in range(1, 21)], 150)
            self.wait(1500)
            self.assertEqual(self.names(), [1, 22], button)
            self.is_playing('Tone 2')
            self.finish()

    def test_every_song(self):
        for playing in (True, False):
            self.setUp()
            h = self.session(songs=5, seconds=30)
            self.like('Tone 2', 'Liked')
            if playing:
                self.go(LIBRARY)
                self.press('Tone 2')
                self.until_heard(h)
            self.delete_by_phone(*(f'Tone {i}' for i in range(1, 6)))
            self.wait(1500)
            self.assertEqual(self.marks(), [])
            self.assertEqual(self.music_files(), [])
            self.go(LIBRARY)
            self.assertTrue(self.says('No songs yet'), self.show())
            self.quiet(h, 'without songs', 1500)
            self.go(BLUETOOTH)
            self.assertTrue(self.says('Connected'), self.show())
            self.hide_app()
            self.tones(2, 30)
            self.show_app()
            self.play_pause()
            self.until_heard(h)
            self.is_playing('Tone 1')
            self.assertEqual(self.titles('Liked'), [], 'deleted for good, also from the playlist')
            self.finish()

    def test_paused_or_at_rest_it_stays_that_way(self):
        for doing in ('paused', 'at rest'):
            self.setUp()
            h = self.session(songs=4, seconds=30)
            self.go(LIBRARY)
            self.press('Tone 2')
            self.until_heard(h, 200)
            self.play_pause()
            self.wait(1500)
            if doing == 'at rest':
                self.wait(70000)
            self.delete_by_phone('Tone 2', 'Tone 4')
            self.wait(500)
            self.quiet(h, doing, 3000)
            self.go(PLAYER)
            self.assertTrue(self.says('Tone 3', '0:00'), self.show())
            self.play_pause()
            self.until_heard(h, ms=9000)
            self.is_playing('Tone 3')
            self.assertEqual(self.music_files(), [1, 3])
            self.finish()

    def test_a_playlist_goes_on_with_its_own_songs(self):
        h = self.session(songs=5, seconds=30)
        [self.like(f'Tone {i}', 'List 2') for i in (4, 2, 5)]
        self.open_list('List 2')
        self.press('Tone 4')
        self.until_heard(h, 200)
        self.delete_by_phone('Tone 4', 'Tone 1')
        self.wait(2500)
        self.is_playing('Tone 2')
        self.assertEqual(self.titles('List 2'), ['Tone 2', 'Tone 5'])
        self.go(PLAYER)
        self.press('/next.bin')
        self.until_heard(h)
        self.is_playing('Tone 5')
        self.delete_by_phone('Tone 5')
        self.wait(1000)
        self.is_playing('Tone 2')
        self.delete_by_phone('Tone 2')
        self.wait(1000)
        self.quiet(h, 'after the only song of the playlist', 2000)
        self.assertEqual(self.titles('List 2'), [])
        self.assertEqual(self.titles(LIBRARY), ['Tone 3'])
        h = self.wake(self.saved())
        self.assertEqual((self.titles('List 2'), self.titles(LIBRARY)), ([], ['Tone 3']))
        self.finish()

    def test_as_on_the_band_in_the_list_in_order(self):
        self.as_on_the_band('list', 0)

    def test_as_on_the_band_in_the_list_repeating_all(self):
        self.as_on_the_band('list', 1)

    def test_as_on_the_band_in_the_list_repeating_one(self):
        self.as_on_the_band('list', 2)

    def test_as_on_the_band_in_a_playlist_in_order(self):
        self.as_on_the_band('playlist', 0)

    def test_as_on_the_band_in_a_playlist_repeating_all(self):
        self.as_on_the_band('playlist', 1)

    def test_as_on_the_band_in_a_playlist_repeating_one(self):
        self.as_on_the_band('playlist', 2)

    def as_on_the_band(self, where, orders):
        """Which song comes next, and whether it plays, is the same as with the button on the page."""
        for song, playing in [(s, p) for s in (1, 2, 4) for p in (True, False)]:
            seen = []
            for how in ('button', 'phone'):
                self.setUp()
                h = self.session(songs=4, seconds=30)
                [self.like(f'Tone {i}', 'List 1') for i in (4, 1, 2) if where == 'playlist']
                self.go(LIBRARY) if where == 'list' else self.open_list('List 1')
                [self.press_order() for _ in range(orders)]
                self.press(f'Tone {song}')
                self.until_heard(h)
                playing or (self.play_pause(), self.wait(700))
                if how == 'button':
                    self.go(SONG)
                    self.press('Delete song')
                    self.press('Tap again')
                else:
                    self.delete_by_phone(f'Tone {song}')
                self.wait(2500)
                self.go(PLAYER)
                seen.append(
                    (
                        self.texts()[0], self.title == 'Playing', self.order_of(), self.titles('List 1'),
                        self.titles(LIBRARY), self.music_files()
                    )
                )
                self.finish()
            self.assertEqual(*seen, (song, playing))

    # --- when it is not that simple
    def test_before_the_player_was_opened(self):
        """After a restart the module is loaded, but nobody has opened the player: the playlists are not even
        read.
        """
        self.session(songs=4)
        [self.like(f'Tone {i}', 'Liked') for i in (3, 1)]
        self.like('Tone 3', 'List 1')
        files = self.saved()
        self.setUp()
        self.files = dict(files)
        self.found = [(AIRPODS, Headphones(paired=True))]
        self.assertEqual(self.call('canopus_mod_activate', CTX), 0)
        self.delete_by_phone('Tone 3', 'Tone 4')
        self.assertEqual((self.asked_times, self.music_files()), (1, [1, 2]))
        left = dict(self.files)
        for how in ('opened now', 'after another restart'):
            self.show_app() if how == 'opened now' else self.wake(left)
            self.assertEqual(self.titles(LIBRARY), ['Tone 1', 'Tone 2'], how)
            self.assertEqual((self.titles('Liked'), self.titles('List 1')), (['Tone 1'], []), how)
            self.play_pause()
            self.until_heard(self.found[0][1], ms=9000)
            self.is_playing('Tone 1')
            self.finish()

    def test_nothing_happens_to_songs_that_nobody_chose(self):
        h = self.session(songs=3, seconds=30)
        self.play_pause()
        self.until_heard(h)
        before = {n: b for n, b in self.files.items() if MARKET in n}
        for marks in ([], [0], [1, 2, 3], [0xFFFFFFFF] * 119):
            self.assertEqual(self.ask_to_delete(marks)[:2], (0, 0))
        self.assertEqual({n: b for n, b in self.files.items() if MARKET in n}, before)
        marks = {t: m for t, m, _ in self.marks()}
        for _ in range(3):
            self.assertEqual(
                self.ask_to_delete([marks['Tone 2'], 5, marks['Tone 2']])[:2],
                (0, 0),
                'again and again, twice in one message, and next to one that is not there'
            )
        self.assertEqual(self.music_files(), [1, 3])
        self.is_playing('Tone 1')
        self.assertEqual(
            {t: m for t, m, _ in self.marks()},
            {t: m for t, m in marks.items() if t != 'Tone 2'},
            'the others keep their marks'
        )
        self.finish()
        for bad in (b'\x14\1\0', b'\x14\1\2\0' + b'\1\2\3\4', b'\x14\1\1\0' + b'\1\2\3'):
            self.assertEqual(self.ask_player(bad)[2], 1, 'a torn message')
            self.assertEqual(self.music_files(), [1, 3])

    def test_songs_that_came_after_the_player_was_opened(self):
        """A pack is installed while the player rests in the background. The phone sees its songs at once, and
        can delete them at once.
        """
        for playing in (True, False):
            self.setUp()
            h = self.session(songs=3, seconds=30)
            self.go(LIBRARY)
            self.press('Tone 2')
            self.until_heard(h)
            playing or (self.play_pause(), self.wait(700))
            self.hide_app()
            self.install(
                730418299, pack([('Other 1', 'Someone', tone(900, 3)), ('Other 2', 'Someone', tone(700, 3))])
            )
            self.assertEqual(len(self.marks()), 5)
            since = len(h.heard)
            self.delete_by_phone('Other 1', 'Tone 3')
            self.assertEqual(sorted(t for t, _, _ in self.marks()), ['Other 2', 'Tone 1', 'Tone 2'])
            self.wait(1500)
            playing and self.assertLess(self.longest_pause(h, since - 1), 60)
            self.show_app()
            self.assertEqual(self.titles(LIBRARY), ['Other 2', 'Tone 1', 'Tone 2'])
            self.go(PLAYER)
            self.assertTrue(self.says('Tone 2', 'Playing' if playing else 'Paused'), self.show())
            self.finish()

    def test_a_whole_message_full_of_songs(self):
        songs = [(f'Tone {i}', 'Artist', tone(300, 3)[:12000 + i]) for i in range(1, 251)]
        self.install(730418301, pack(songs))
        h = Headphones()
        self.found = [(AIRPODS, h)]
        self.start_app()
        marks = self.marks()
        self.assertEqual(len(marks), 250)
        self.assertEqual(len({m for _, m, _ in marks}), 250)
        doomed = [m for t, m, _ in marks if int(t.split()[1]) % 2]
        for n in range(0, 125, 119):
            self.uses = 0
            self.assertEqual(self.ask_to_delete(doomed[n:n + 119])[:2], (0, 0))
            uses = self.uses
        self.assertEqual(self.music_files(), list(range(2, 251, 2)))
        self.assertEqual([t for t, _, _ in self.marks()], [f'Tone {i}' for i in range(2, 251, 2)])
        self.finish()

    def test_the_same_song_in_two_packs(self):
        """Two copies have two marks. The playlists lose the song with the last one."""
        self.session(songs=3)
        self.hide_app()
        self.install(
            730418299, pack([('Other', 'Someone', tone(900, 3)), ('Tone 2', 'Artist 2', tone(400, 3))])
        )
        self.show_app()
        self.like('Tone 2', 'Liked')
        mark = lambda n: zlib.crc32(self.files[f'{MARKET}/{n}/songs.bin'][64 + 512:][:512] + str(n).encode())
        self.assertEqual({m for t, m, _ in self.marks() if t == 'Tone 2'}, {mark(730418299), mark(730418301)})
        for mark, left, liked in (
            (mark(730418301), ['Other', 'Tone 2', 'Tone 1', 'Tone 3'], ['Tone 2']),
            (mark(730418299), ['Other', 'Tone 1', 'Tone 3'], [])
        ):
            self.assertEqual(self.ask_to_delete([mark])[:2], (0, 0))
            self.wait(700)
            self.assertEqual(self.titles(LIBRARY), left)
            self.assertEqual(self.titles('Liked'), liked)
        self.finish()

    def test_the_song_whose_delete_button_was_tapped_once(self):
        """The phone is faster than the second tap, and that one must not hit the song that is there now."""
        for others in ((), ('Tone 3',)):
            self.setUp()
            h = self.session(songs=4, seconds=30)
            self.go(LIBRARY)
            self.press('Tone 2')
            self.until_heard(h)
            self.go(SONG)
            self.press('Delete song')
            second = next(i[2] for i in self.items if i[0] == 'box' and i[2] and i[2] >> 24 == 25)
            self.delete_by_phone('Tone 2', *others)
            self.raw(self.fn['tap'], SONG, second)
            self.wait(2500)
            self.assertEqual(self.music_files(), [1, 4] if others else [1, 3, 4])
            self.is_playing('Tone 4' if others else 'Tone 3')
            self.finish()

    def test_a_song_that_is_being_deleted_on_the_band(self):
        """Delete was tapped twice, its file is still open, and now the phone wants the same song and another
        one.
        """
        h = self.session(songs=4, seconds=30)
        self.play_pause()
        self.until_heard(h)
        marks = {t: m for t, m, _ in self.marks()}
        self.block(400)
        self.go(SONG)
        self.press('Delete song')
        self.press('Tap again')
        status, left, _ = self.ask_to_delete([marks['Tone 1'], marks['Tone 3']])
        self.assertEqual((status, left), (0, 2), 'not yet')
        self.wait(2000)
        self.assertEqual(self.ask_to_delete([marks['Tone 1'], marks['Tone 3']])[:2], (0, 0))
        self.wait(1500)
        self.assertEqual(self.music_files(), [2, 4])
        self.is_playing('Tone 2')
        self.finish()

    def test_the_bluetooth_task_is_busy(self):
        """Its file is closed by that task. If it stands still, the phone is told so and asks again; the music
        goes on by itself with the next song.
        """
        for ms in (0, 60, 250, 500, 1100, 2500):
            self.setUp()
            h = self.session(songs=4, seconds=30)
            self.go(LIBRARY)
            self.press('Tone 2')
            self.until_heard(h, 200)
            self.block(ms) if ms else None
            self.delete_by_phone('Tone 2', 'Tone 3')
            self.wait(3500)
            self.assertEqual(self.music_files(), [1, 4], f'{ms} ms')
            self.is_playing('Tone 4')
            self.plays(h, f'{ms} ms', 1500)
            self.finish()

    def test_somebody_has_the_core(self):
        for ms in (20, 100, 400):
            self.setUp()
            h = self.session(songs=4, seconds=30)
            self.play_pause()
            self.until_heard(h, 200)
            self.hold(ms)
            self.delete_by_phone('Tone 1', 'Tone 2')
            self.wait(2500)
            self.assertEqual(self.music_files(), [3, 4], f'{ms} ms')
            self.is_playing('Tone 3')
            self.finish()

    def test_the_storage_is_busy(self):
        for ms in (200, 1000, 3000):
            self.setUp()
            h = self.session(songs=4, seconds=30)
            self.play_pause()
            self.until_heard(h, 200)
            self.storage_busy(ms)
            self.delete_by_phone('Tone 1', 'Tone 4')
            self.wait(ms + 2500)
            self.assertEqual(self.music_files(), [2, 3], f'{ms} ms')
            self.is_playing('Tone 2')
            self.finish()

    def test_bluetooth_is_off_or_the_headphones_are_away(self):
        for what in ('off', 'away'):
            self.setUp()
            self.real_owner()
            h = self.session(songs=4, seconds=30)
            self.play_pause()
            self.until_heard(h, 200)
            self.leave() if what == 'away' else self.switch_off()
            self.wait(500)
            self.delete_by_phone('Tone 1', 'Tone 3')
            self.wait(1500)
            self.assertEqual(self.music_files(), [2, 4], what)
            self.assertEqual(self.titles(LIBRARY), ['Tone 2', 'Tone 4'])
            self.go(PLAYER)
            self.assertTrue(self.says('Tone 2', '0:00'), self.show())
            if what == 'off':
                self.switch_on()
                self.wait(1500)
            self.go(BLUETOOTH)
            self.press('Reconnect')
            self.until(lambda: self.says('Connected'), 15000, 'the connection')
            self.go(PLAYER)
            self.says('Playing') or self.play_pause()
            self.until_heard(h, ms=9000)
            self.is_playing('Tone 2')
            self.finish()

    def test_play_was_tapped_and_the_headphones_are_still_being_called(self):
        h = self.again(songs=4)
        self.start_app()
        keep = self.slow_dial(1500)
        self.go(LIBRARY)
        self.press('Tone 2')
        self.wait(400)
        self.delete_by_phone('Tone 2')
        self.dial = keep
        self.wait(9000)
        self.assertEqual(self.music_files(), [1, 3, 4])
        self.plays(h, 'the next song')
        self.is_playing('Tone 3')
        self.finish()

    def test_a_song_repeats(self):
        """Repeat one, and that one goes: the next song plays, and then that one repeats."""
        h = self.session(songs=4, seconds=3)
        self.go(PLAYER)
        self.press_order(2)
        self.assertEqual(self.order_of(), 'Repeat one')
        self.go(LIBRARY)
        self.press('Tone 2')
        self.wait(4500)
        self.assertEqual(set(self.names()[-2:]), {2})
        self.delete_by_phone('Tone 2')
        self.wait(8000)
        self.assertEqual(self.names()[-2:], [3, 3])
        self.plays(h, 'again and again', 1500)
        self.finish()

    def test_a_file_that_cannot_be_deleted(self):
        """The storage refuses: the phone is told, nothing is lost, and later it works."""
        h = self.session(songs=4, seconds=30)
        self.play_pause()
        self.until_heard(h)
        marks = {t: m for t, m, _ in self.marks()}
        self.no_writing = True
        status, value, _ = self.ask_to_delete([marks['Tone 2'], marks['Tone 3']])
        self.no_writing = False
        self.assertEqual(status, 5, (status, value))
        self.assertGreater(value, 0)
        self.assertEqual(self.music_files(), [1, 2, 3, 4], 'their music without a song would be lost storage')
        self.assertEqual(len(self.marks()), 4)
        self.wait(1500)
        self.is_playing('Tone 1')
        self.delete_by_phone('Tone 2', 'Tone 3')
        self.assertEqual(self.music_files(), [1, 4])
        self.finish()

    def test_a_power_cut_while_songs_are_deleted(self):
        h = self.session(songs=5, seconds=8)
        [self.like(f'Tone {i}', 'Liked') for i in (2, 3, 4)]
        self.go(LIBRARY)
        self.press('Tone 2')
        self.wait(300)
        self.play_pause()
        files = self.saved()
        everything = [f'Tone {i}' for i in range(1, 6)]
        cuts = 0
        for playing in (False, True):
            def before(h):
                playing and (self.play_pause(), self.until_heard(h, ms=9000))

            for n, left, cut in self.until_cut(
                files, before, lambda h: (self.delete_by_phone('Tone 2', 'Tone 4'), self.wait(1500))
            ):
                cuts += cut
                h = self.wake(left)
                songs = self.titles(LIBRARY)
                liked = self.titles('Liked')
                self.assertEqual(
                    [t for t in songs if t not in ('Tone 2', 'Tone 4')], ['Tone 1', 'Tone 3', 'Tone 5'], n
                )
                self.assertEqual([t for t in liked if t not in ('Tone 2', 'Tone 4')], ['Tone 3'], n)
                self.assertEqual(songs, sorted(songs))
                for i, t in enumerate(everything, 1):
                    self.assertTrue(
                        t not in songs or i in self.music_files(),
                        f'{n}: {t} is in the list without its music'
                    )
                there = [t for t, _, _ in self.marks() if t in ('Tone 2', 'Tone 4')]
                there and self.delete_by_phone(*there)
                self.wait(500)
                self.assertEqual(
                    self.titles(LIBRARY), ['Tone 1', 'Tone 3', 'Tone 5'], f'{n}: the phone asks for the rest'
                )
                self.assertEqual(self.titles('Liked'), ['Tone 3'])
        self.assertGreater(cuts, 8)

    # --- a song is on its way
    def stream_of(self, title, seconds=3):
        """The stream of a song as the plugin sends it: its record, zeros, the music."""
        music = tone(900, seconds)
        record = pack([(title, 'Someone', music)])['songs.bin'][64:]
        stream = record.ljust(4096, b'\0') + music
        return stream, len(music), zlib.crc32(stream), zlib.crc32(record)

    def send_song(self, title, meanwhile=lambda piece: None):
        stream, size, total, record = self.stream_of(title)
        a = self.ask_player(struct.pack('<4B4I', 0x10, 1, 0, 0, total, 0, size, record))
        self.assertEqual(struct.unpack_from('<xxBxI', a), (0, 0))
        pieces = -(-len(stream) // 472)
        for piece in range(pieces):
            said = self.tell_player(
                struct.pack('<4BI', 0x11, total & 255, 0, 0, piece) + stream[472 * piece:472 * piece + 472]
            )
            self.assertFalse([a for a in said if a[0] == 0xC1], f'trouble at piece {piece}')
            self.wait(5)
            meanwhile(piece)
        a = self.ask_player(struct.pack('<4BI', 0x12, 2, 0, 0, total))  # its number
        self.assertEqual(a[2], 0, a.hex())
        return struct.unpack_from('<I', a, 4)[0]

    def test_while_a_song_comes_from_the_phone(self):
        """Songs of the same folder go while the next one arrives, with music and without."""
        for playing in (False, True):
            self.setUp()
            h = self.session(songs=2, seconds=30)
            own = [self.send_song(f'Direct {i}') for i in (1, 2, 3)]
            self.assertEqual(own, [1, 2, 3])
            self.wait(600)
            self.assertEqual([t for t, _, sent in self.marks() if sent], ['Direct 1', 'Direct 2', 'Direct 3'])
            self.hide_app()
            self.show_app()
            self.like('Direct 2', 'Liked')
            self.go(LIBRARY)
            self.press('Direct 2')
            self.until_heard(h) if playing else self.play_pause()
            number = self.send_song(
                'Direct 4', lambda piece: piece == 100 and self.delete_by_phone('Direct 2', 'Tone 1')
            )
            self.wait(2500)
            self.assertEqual(
                sorted(t for t, _, _ in self.marks()), ['Direct 1', 'Direct 3', 'Direct 4', 'Tone 2']
            )
            self.assertEqual(self.music_files(OWN), sorted({1, 3, number}))
            self.assertEqual(self.files[f'{OWN}/s{number:03}.bin'], tone(900, 3))
            self.assertEqual(self.titles('Liked'), [])
            self.go(LIBRARY)
            self.press('Direct 4')
            self.until_heard(h, ms=9000)
            self.is_playing('Direct 4')
            self.assertEqual(
                self.send_song('Direct 5'), 2 if number != 2 else 4, 'the free place is used again'
            )
            self.finish()


def load_tests(loader, tests, pattern):
    return unittest.TestSuite(Phone(n) for n in sorted(vars(Phone)) if n.startswith('test_'))


if __name__ == '__main__':
    if len(sys.argv) > 1:
        unittest.main()
    from concurrent.futures import ThreadPoolExecutor
    for hertz in (300, 400, 500, 600, 700, 900):
        for seconds in (3, 8, 30):
            tone(hertz, seconds)
    names = [n for n in sorted(vars(Phone)) if n.startswith('test_')]

    def run(n):
        t = time.monotonic()
        r = subprocess.run([sys.executable, __file__, 'Phone.' + n], capture_output=True, text=True)
        return n, r, time.monotonic() - t

    with ThreadPoolExecutor(
        int(os.environ.get('BENCH_JOBS') or max(2, (os.cpu_count() or 2) * 9 // 16))
    ) as pool:
        results = list(pool.map(run, names))
    for n, r, t in results:
        print(f'{"ok  " if r.returncode == 0 else "FAIL"} {n[5:].replace("_", " ")} ({t:.0f} s)')
        r.returncode and print(r.stderr[-2500:])
    sys.exit(any(r.returncode for _, r, _ in results))
