#!/usr/bin/env python3
"""Playlists, deleting and the song files: what must never get lost, and what must never be mixed up.

Nearly every scenario was a fault once. The random sessions check every step against a simple model of what the wearer saw and did: no
other song may be deleted, added or played than the one on the page, and playlists have to survive packs that are
built anew, songs from the phone, songs that the phone deletes, playlists and settings that it changes, restarts, and
power cuts before any change on the flash.

usage: band10_player_lists.py [RANDOM SESSIONS]   default 48; environment as for band10_player_bench.py
       band10_player_lists.py --seed N            one session with everything that happened in it
"""
import os, random, struct, subprocess, sys, time, unittest, zlib
from pathlib import Path

sys.path.insert(0, os.environ.get('BAND10_TESTS') or str(Path(__file__).resolve().parent))
from band10_player_hard import *
from band10_player_hard import Hard

PACK = f'{MARKET}/730418301'


class Lists(Hard):
    steps = None  # so many ms does the page's task need for each change on the flash
    cut = False
    flash_calls = None
    slow = 0

    def setUp(self):
        super().setUp()
        self.leave_out_the_sound()

    # --- the band's flash. A power cut comes before a change or after it, never in the middle of one.
    def change(self):
        if self.steps is not None:
            if self.steps == 0:
                self.cut = True
                raise RuntimeError('the power is gone')
            self.steps -= 1
        # The storage is taken as long as the change takes, and the others go on meanwhile.
        if self.slow and not (self.owner or self.other or self.napping):
            self.uc.mem_write(STORAGE, b'\0\0')
            self.nap(self.slow)
            self.now < self.busy_until or self.uc.mem_write(STORAGE, b'\1\0')

    def f_open(self):
        self.note_call('open')
        if self.r(1) & 4:
            self.change()
        return super().f_open()

    def f_write(self):
        self.note_call('write')
        self.change()
        return super().f_write()

    def f_read(self):
        self.note_call('read')
        return super().f_read()

    def f_unlink(self):
        self.note_call('unlink')
        if self.string(self.r(0)).decode() in self.files:
            self.change()
        return super().f_unlink()

    def f_rename(self):
        """The firmware removes an existing target first (0x0c39578a) and then renames (0x0c395796)."""
        self.note_call('rename')
        old, new = (self.string(self.r(i)).decode() for i in (0, 1))
        if old not in self.files:
            return -1 & 0xFFFFFFFF
        if new in self.files:
            self.change()
            del self.files[new]
        self.change()
        self.files[new] = self.files.pop(old)
        return 0

    def note_call(self, what):
        if self.flash_calls is not None:
            self.flash_calls.append((what, self.rd(self.lock(), 1)[0]))

    # --- shortcuts
    def wake(self, files, h=None):
        """The band after a restart, with these files on it."""
        self.setUp()
        self.files = dict(files)
        h = h or Headphones(paired=True)
        self.found = [(AIRPODS, h)]
        self.start_app()
        return h

    def titles(self, page=None):
        """What stands in the list on the page; the library is page 0."""
        if page is not None:
            self.open_list(page) if page else self.go(LIBRARY)
        return [
            i[3]
            for i in self.items
            if i[0] == 'text' and i[1][0] == 24 and i[3].split()[:1] and i[3].split()[0] in PREFIXES
        ]

    like, open_list, in_lists = Player.like, Player.open_list, Player.in_lists

    def f_seek(self):
        r = super().f_seek()
        self.seeks = getattr(self, 'seeks', []) + [r if '/s0' in self.fds[self.r(0)][0] else 0]
        return r

    def known(self):
        t = type(self)('known')
        t.setUp()
        t.session(songs=1)
        t.wait(1500)
        return t.files[PEER]

    def until_cut(self, files, before, doing, most=60):
        """Lets the power fail before each change that `doing` makes to the flash; yields what is left on it.
        """
        for n in range(most):
            h = self.wake(files)
            before(h)
            self.steps, self.cut = n, False
            try:
                doing(h)
            except Exception:
                if not self.cut:
                    raise
            self.steps = None
            yield n, dict(self.files), self.cut
            if not self.cut:
                return
        self.fail('it never came to an end')

    def saved(self):
        self.hide_app()
        return dict(self.files)

    def test_a_power_cut_never_costs_the_playlists(self):
        h = self.session(songs=4)
        self.like('Tone 3', 'Liked', 'List 2')
        files = self.saved()
        lost = []
        for n, left, cut in self.until_cut(files, lambda h: None, lambda h: self.like('Tone 1', 'Liked')):
            h = self.wake(left)
            self.like('Tone 4', 'List 1')
            h = self.wake(self.saved())
            if 'Tone 3' not in self.titles('Liked') or 'Tone 3' not in self.titles('List 2'):
                lost.append(n)
        self.assertEqual(lost, [], f'cut before these changes, the playlists are gone (of {n})')

    def test_a_power_cut_never_costs_the_settings(self):
        h = self.session(songs=4, seconds=8)
        self.go(SOUND)
        self.press('Quality')
        self.go(PLAYER)
        self.press_order()
        self.go(LIBRARY)
        self.press('Tone 3')
        self.wait(3000)
        self.play_pause()
        files = self.saved()
        lost = []
        for n, left, cut in self.until_cut(
            files, lambda h: None, lambda h: (self.go(SOUND), self.press('Quality'))
        ):
            h = self.wake(left)
            self.go(PLAYER)
            song = self.says('Tone 3', '0:02')
            order = self.order_of() == 'Repeat all'
            if not (song and order):
                lost.append(n)
        self.assertEqual(lost, [], f'cut before these changes, the settings are gone (of {n})')

    def test_a_power_cut_while_a_song_is_deleted(self):
        h = self.session(songs=4)
        self.like('Tone 2', 'Liked')
        self.like('Tone 3', 'Liked')
        self.go(LIBRARY)
        self.press('Tone 2')
        self.wait(300)
        self.play_pause()
        files = self.saved()

        def delete(h):
            self.go(SONG)
            self.press('Delete song')
            self.press('Tap again')
            self.wait(1500)

        for n, left, cut in self.until_cut(files, lambda h: None, delete):
            h = self.wake(left)
            songs = self.titles(LIBRARY)
            liked = self.titles('Liked')
            self.assertIn(
                songs, (['Tone 1', 'Tone 2', 'Tone 3', 'Tone 4'], ['Tone 1', 'Tone 3', 'Tone 4']), n
            )
            self.assertEqual([t for t in liked if t != 'Tone 2'], ['Tone 3'], n)
            for i, t in enumerate(('Tone 1', 'Tone 2', 'Tone 3', 'Tone 4'), 1):
                self.assertTrue(
                    t not in songs or f'{PACK}/s00{i}.bin' in left,
                    f'{n}: {t} is in the list without its music'
                )

    def test_the_second_tap_never_hits_what_came_in_its_place(self):
        """The pack is installed again, with one more song in front, while the page still shows a song of the
        old one.
        """
        songs = [(f'Tone {i}', f'Artist {i}', tone(300 + 100 * i, 3)) for i in (1, 2, 3)]
        h = self.session(songs=1)
        self.hide_app()
        self.install(730418301, pack(songs))
        self.show_app()
        self.go(LIBRARY)
        self.press('Tone 2')
        self.until_heard(h)
        self.play_pause()
        self.wait(500)
        self.go(SONG)
        self.assertTrue(self.says('Tone 2'))
        self.press('Delete song')
        self.remove(730418301)
        self.install(730418301, pack([('New song', 'Artist', tone(900, 3)), *songs]))
        self.press('Tap again')
        self.wait(1500)
        self.hide_app()
        self.show_app()
        left = self.titles(LIBRARY)
        self.assertEqual(
            [t for t in left if t != 'Tone 2'], ['New song', 'Tone 1', 'Tone 3'], 'another song was deleted'
        )
        self.assertEqual(len([n for n in self.files if '/s0' in n]), len(left))
        self.finish()

    def test_a_rebuilt_pack_does_not_change_what_plays(self):
        """The pack was built again with one more song in front and installed over the old one. The playlist
        goes on with its own songs.
        """
        a, b, c, n = (
            ('Tone 1', 'Artist 1', tone(300, 8)),
            ('Tone 2', 'Artist 2', tone(400, 8)),
            ('Tone 3', 'Artist 3', tone(500, 8)),
            ('New song', 'Artist', tone(900, 8))
        )
        h = self.session(songs=3, seconds=8)
        self.like('Tone 1', 'Liked')
        self.like('Tone 3', 'Liked')
        self.open_list('Liked')
        self.press('Tone 1')
        self.wait(3000)
        self.play_pause()
        self.wait(500)
        self.hide_app()
        self.remove(730418301)
        self.install(730418301, pack([n, a, b, c]))
        self.show_app(PLAYER)
        self.assertTrue(self.says('Tone 1', '0:0'), 'the current song is another one now: ' + self.show())
        self.press('/next.bin')
        self.until_heard(h)
        self.assertTrue(self.says('Tone 3', 'Playing'), 'not in the playlist: ' + self.show())

    def test_the_song_from_before_the_restart_is_gone(self):
        self.install(730418299, pack([('Other', 'Someone', tone(900, 30))]))
        h = self.session(songs=3, seconds=30)
        self.go(LIBRARY)
        self.press('Other')
        self.wait(9000)
        self.play_pause()
        files = self.saved()
        files = {n: b for n, b in files.items() if '730418299' not in n}
        h = self.wake(files)
        self.go(PLAYER)
        self.assertTrue(self.says('Tone 1', '0:00'), 'another song, but the old place in it: ' + self.show())
        self.seeks = []
        self.play_pause()
        self.until_heard(h, ms=9000)
        self.assertFalse([s for s in self.seeks if s], 'it starts in the middle')

    def test_no_songs_after_the_restart_and_others_later(self):
        """The pack is not there when the band has restarted. Later there is another one, or the old one comes
        back.
        """
        h = self.session(songs=4, seconds=30)
        self.like('Tone 3', 'List 2')
        self.open_list('List 2')
        self.press_order()
        self.press('Tone 3')
        self.wait(9000)
        self.play_pause()
        files = self.saved()
        for what in ('another pack', 'the old one'):
            self.wake({n: b for n, b in files.items() if MARKET not in n})
            self.assertTrue(self.says('No songs yet'), self.show())
            self.wake(self.saved())
            self.hide_app()
            if what == 'another pack':
                self.install(
                    730418299, pack([(f'Other {i}', 'Someone', tone(300 + 100 * i, 30)) for i in range(1, 6)])
                )
            else:
                self.files.update({n: b for n, b in files.items() if MARKET in n})
            self.show_app(PLAYER)
            self.assertTrue(
                self.says('Other 1', '0:00') if what == 'another pack' else self.says('Tone 3', '0:08'),
                f'{what}: {self.show()}'
            )
            self.assertEqual(self.order_of(), 'Repeat all' if what == 'the old one' else 'In order', what)

    def test_the_same_song_in_two_packs(self):
        """It is one song in a playlist. Deleting one copy leaves it there with the other one."""
        h = self.session(songs=3)
        self.hide_app()
        self.install(
            730418299, pack([('Other', 'Someone', tone(900, 3)), ('Tone 2', 'Artist 2', tone(400, 3))])
        )
        self.show_app()
        self.assertEqual(self.titles(LIBRARY), ['Other', 'Tone 2', 'Tone 1', 'Tone 2', 'Tone 3'])
        self.like('Tone 2', 'Liked')
        self.assertEqual(self.titles('Liked'), ['Tone 2'])
        for left in (['Other', 'Tone 1', 'Tone 2', 'Tone 3'], ['Other', 'Tone 1', 'Tone 3']):
            self.go(LIBRARY)
            self.press('Tone 2')
            self.wait(300)
            self.go(SONG)
            self.press('Delete song')
            self.press('Tap again')
            self.wait(1500)
            self.assertEqual(self.titles(LIBRARY), left)
            self.assertEqual(self.titles('Liked'), [t for t in left if t == 'Tone 2'])
        self.finish()

    def test_a_song_without_sound_does_not_cost_the_connection(self):
        for what, music in (
            ('zeros', bytes(200000)),
            ('noise', random.Random(1).randbytes(200000)),
            ('a few zeros', bytes(3000)),
            ('a short rest of a song', tone(300, 3)[-3000:])
        ):
            h = Headphones()
            self.setUp()
            h = self.session(songs=1)
            self.files[f'{PACK}/s001.bin'] = music
            dials = len(self.channels)
            self.play_pause()
            self.wait(16000)
            self.assertEqual(len(self.channels), dials, f'{what}: connected anew, {self.show()}')
            self.go(BLUETOOTH)
            self.assertTrue(self.says('Connected'), f'{what}: {self.show()}')

    def test_a_song_without_sound_is_not_repeated_for_ever(self):
        h = self.session(songs=2)
        self.go(PLAYER)
        self.press_order(2)
        self.assertEqual(self.order_of(), 'Repeat one')
        self.files[f'{PACK}/s001.bin'] = bytes(20000)
        self.played.clear()
        self.play_pause()
        self.wait(1500)
        self.assertLess(len([n for n in self.played if n.endswith('s001.bin')]), 4, 'again and again')
        self.go(PLAYER)
        self.assertTrue(self.says('Tone 2'), self.show())
        self.plays(h, 'the song after it', 1500)
        self.finish()

    def test_the_core_is_busy_when_the_packs_have_changed(self):
        h = self.session(songs=3)
        self.like('Tone 2', 'List 1')
        self.go(PLAYER)
        self.play_pause()
        self.wait(500)
        self.hide_app()
        self.install(
            730418299, pack([('Other 1', 'Someone', tone(900, 8)), ('Other 2', 'Someone', tone(700, 8))])
        )
        self.hold(200)
        self.show_app()
        self.wait(1500)
        self.go(SONG)
        self.assertTrue(self.says('Tone 2'), self.show())
        self.press('Liked')
        self.assertEqual(self.titles('Liked'), ['Tone 2'], 'another song was added')
        self.go(LIBRARY)
        self.assertEqual(self.titles(), ['Other 1', 'Other 2', 'Tone 1', 'Tone 2', 'Tone 3'])
        self.press('Tone 1')
        self.until_heard(h)
        self.assertTrue(self.says('Tone 1', 'Playing'), 'another song plays: ' + self.show())
        self.finish()

    def test_next_right_after_deleting(self):
        """The second tap on Delete, and Next before the file is gone."""
        h = self.session(songs=4, seconds=8)
        self.play_pause()
        self.until_heard(h)
        self.go(SONG)
        self.press('Delete song')
        action = next(i[2] for i in self.items if i[0] == 'box' and i[2] and i[2] >> 24 == 25)
        self.raw(self.fn['tap'], self.page, action)
        self.raw(self.fn['tap'], PLAYER, 3 << 24)
        self.wait(4000)
        self.go(PLAYER)
        self.assertTrue(self.says('Playing'), 'the music has stopped: ' + self.show())
        self.finish()

    def test_headphones_that_leave_the_start_unanswered_are_called_anew(self):
        """Their stream is open, the question to start it gets no answer. The same song has to play over a new
        connection, without a tap.
        """
        h = self.session(songs=2, seconds=30)
        self.first_answer(h, 7, lambda d, usual: None)
        self.play_pause()
        self.wait(14000)
        self.assertTrue(self.says('Tone 1', 'Playing'), self.show())
        self.plays(h, 'by itself')
        self.finish()


def key_of(record):
    """What makes a song this song, as `band_player_core::lists::key` has it."""
    v = 0xCBF29CE484222325
    for b in record[:8] + record[32:224]:
        v = (v ^ b) * 0x100000001B3 & 0xFFFFFFFFFFFFFFFF
    return v


class Keeper(Lists, Random):
    """A random session with playlists, deleting on the band and from the phone, packs that are built anew, songs from the phone, and power cuts.

    A model on this side knows what the wearer did and saw. Nothing may be deleted, added or played but what was on the
    page when it was tapped, and the playlists have to survive everything.
    """
    NAMES = LISTS

    def setUp(self):
        story = getattr(self, 'story', [])
        super().setUp()
        self.story = story
        self.asked = self.expect = self.sound = None
        self.doomed = {}
        self.held_until = 0
        self.first = frozenset()
        self.ready = set()
        self.scan = 0

    starting = False

    def start_app(self):
        self.starting = True
        try:
            self.assertEqual(self.call('canopus_mod_activate', CTX), 0)
        finally:
            self.starting = False
        self.show_app()

    # --- what is on the flash
    def folders(self):
        return [
            f'{MARKET}/{n}'
            for n in sorted(
                {n[len(MARKET) + 1:].split('/')[0] for n in self.files if n.startswith(MARKET + '/')}
            )
        ] + [OWN]

    def records(self, folder):
        b = self.files.get(folder + '/songs.bin', b'')
        return [
            b[64 + 512 * i:][:512]
            for i in range(struct.unpack_from('<H', b, 4)[0] if len(b) >= 64 else 0)
            if len(b) >= 64 + 512 * i + 512
        ]

    def name_in(self, record):
        return record[32:128].split(b'\0')[0].decode()

    def on_band(self, hidden=()):
        return [
            self.name_in(r)
            for f in self.folders()
            for r in self.records(f)
            if r[:4] != bytes(4) and f'{f}/s{struct.unpack_from("<H", r, 8)[0]:03}.bin' not in hidden
        ]

    def title_of(self, path):
        folder, name = path.rsplit('/', 1)
        return next(
            (
                self.name_in(r)
                for r in self.records(folder)
                if struct.unpack_from('<H', r, 8)[0] == int(name[1:4])
            ),
            None
        )

    # --- nothing happens to another song than the one on the page
    def f_unlink(self):
        name = self.string(self.r(0)).decode()
        music = (
            name in self.files
            and name.endswith('.bin')
            and name.rsplit('/', 1)[1][0] == 's'
            and name.rsplit('/', 1)[1][1:4].isdigit()
        )
        r = super().f_unlink()
        if music:
            title = self.title_of(name)
            # what a power cut left behind
            if self.starting:
                self.assertNotIn(
                    name,
                    self.by_mark().values(),
                    'the player starts and removes the music of a song that is there'
                )
                return r
            self.story.append((self.now, 'DELETED', title))
            self.doomed.get(name) == title or self.assertEqual(
                title, self.asked, 'another song was deleted than the one on the page'
            )
            if title not in self.on_band():
                [l.remove(title) for l in self.lists if title in l]
                self.unsure.add(title)
        return r

    def f_open(self):
        name = self.string(self.r(0)).decode()
        fd = super().f_open()
        # by the time it begins the file may be another one
        if '/s0' in name and fd < 1 << 31:
            self.opening = self.title_of(name)
        return fd

    def begins(self, name):
        super().begins(name)
        self.sound = self.opening
        if self.expect:
            want, self.expect = self.expect, None
            self.assertEqual(self.sound, want, 'another song plays than the one that was tapped')

    # --- the phone deletes songs. It knows them by their marks, and asks again until none of them is left
    def by_mark(self):
        return {
            zlib.crc32(
                r + (b'own' if f == OWN else f.rsplit('/', 1)[1].encode())
            ): f'{f}/s{struct.unpack_from("<H", r, 8)[0]:03}.bin'
            for f in self.folders()
            for r in self.records(f)
            if r[:4] != bytes(4)
        }

    def phone_deletes(self, r):
        there = self.marks()
        names = self.by_mark()
        self.assertEqual(
            sorted(m for _, m, _ in there), sorted(names), 'the phone sees other songs than there are'
        )
        if not there:
            return 'nothing there'
        some = r.sample(there, min(len(there), r.choice((1, 1, 1, 2, 3, 12))))
        marks = [m for _, m, _ in some]
        self.doomed = {names[m]: t for t, m, _ in some}
        self.ask_until_gone(marks, lambda: self.all_gone(marks))
        return [t for t, _, _ in some]

    def phone_changes_a_list(self, r):
        """It knows the songs by their keys, and says what it wants to have."""
        names = {k: t for t, _, _, k in self.all_songs()}
        number, how = r.randrange(4), r.choice((self.PUT_IN, self.PUT_IN, self.TAKE_OUT, self.MOVE))
        a = self.ask(5, number, 0, bytes(2))
        if self.refusal(a):
            return 'refused', self.refusal(a)
        keys = self.playlist(number, a)
        known = [k for k in keys if k in names]
        some = r.sample(sorted(names), min(len(names), r.choice((1, 1, 2, 5))))
        to, old = 0, self.lists[number]
        new = list(old)
        if how == self.MOVE:
            if not known:
                return 'nothing to move'
            some, to = [r.choice(known)], r.randrange(len(keys) + 1)
            want = [k for k in keys if k != some[0]]
            want.insert(to, some[0])
            # in the model it comes behind the one that it follows now
            before = [names[k] for k in want[:want.index(some[0])] if names.get(k) in old]
            title = names[some[0]]
            if title in new:
                new.remove(title)
                new.insert(new.index(before[-1]) + 1 if before else 0, title)
        elif how == self.PUT_IN:
            want = keys + [k for k in some if k not in keys]
            new += [t for t in map(names.get, some) if t not in new]
        else:
            want = [k for k in keys if k not in some]
            new = [t for t in new if t not in map(names.get, some)]
        self.doing = 'list', number, new
        a = self.phone_edits(number, how, some, to)
        self.doing = None
        if self.refusal(a):
            return 'refused', self.refusal(a)
        self.lists[number] = new
        self.assertEqual(self.playlist(number, a), want, 'the phone sees another list than it asked for')
        return number, how, [names[k] for k in some], to

    def phone_changes_a_setting(self, r):
        what, which, value = r.choice((
            (self.QUALITY, 0, r.choice((31, 39, 53))), (self.JOINT, 0, r.randrange(2)),
            (self.ORDER, r.randrange(5), r.randrange(4)), (self.VOLUME, 0, r.randrange(128)),
            (self.SLEEP, 0, r.choice((0, 15, 90)))
        ))
        a = self.ask(0x20, what, which, struct.pack('<I', value))
        if self.refusal(a):
            return 'refused', self.refusal(a)
        now = self.phone_sees(a)
        have = [None, None, now.quality, now.joint, None, now.orders[which], now.sleep][what]
        what == self.VOLUME or self.assertEqual(have, value)
        return what, which, value

    def phone_has_a_wish(self, r):
        what = r.choice((self.SEARCH, self.STOP_SEARCH, self.CONNECT, self.CONNECT, self.DISCONNECT))
        self.ask(0x22, what, 0, AIRPODS)
        return what

    def ask_to_delete(self, marks):
        self.expect = None
        return super().ask_to_delete(marks)

    def all_gone(self, marks):
        self.assertFalse([m for m in marks if m in self.by_mark()], 'the player says that they are gone')
        self.doomed = {}
        self.story.append((self.now, 'the phone is done', len(marks)))

    def raw_tap(self, action):
        self.expect = None
        super().tap(action)

    def tap(self, action):
        """A tap, and what the wearer means by it."""
        kind, number, seen = action >> 24, action & 0xFFFFFF, self.texts()
        if kind == 25 and self.says('Tap again'):
            self.asked = seen[0]
        row = None
        if kind == 12:
            box = next(i[1] for i in self.items if i[0] == 'box' and i[2] == action)
            row = next(
                (
                    i[3]
                    for i in reversed(self.items)
                    if i[0] == 'text' and box[1] <= i[1][1] < box[1] + box[3] // 2
                ),
                None
            )
        # the song whose title stands on top of both pages that can do it
        if kind in (23, 24):
            self.doing = (kind, number, seen[0])
        before = self.files.get(PLAYLISTS)
        self.raw_tap(action)
        # it may have to wait for the headphones
        if row and self.page == PLAYER and row.split()[0] in PREFIXES and self.sound != row:
            self.expect = None
        # If the next song has just begun, the player takes no notice of such a tap.
        if kind in (23, 24):
            self.finished() if self.files.get(PLAYLISTS) != before else setattr(self, 'doing', None)

    def finished(self):
        """The change of a playlist has come to its end."""
        (kind, number, title), self.doing = self.doing, None
        l = self.lists[number]
        self.story.append((self.now, 'add to' if kind == 23 else 'remove from', number, title))
        if kind == 23:
            title in l or l.append(title)
        elif title in l:
            l.remove(title)

    def shown_list(self, name=None):
        """All titles of a list, page after page."""
        self.go(LIBRARY)
        if name is not None:
            self.raw_tap(22 << 24 | self.NAMES.index(name))
        out = []
        while any(i[2] and i[2] >> 24 == 13 and i[2] & 0xFFFFFF < self.first_row() for i in self.items):
            self.raw_tap(min(i[2] for i in self.items if i[2] >> 24 == 13))
        for _ in range(80):
            out += self.titles()
            on = [i[2] for i in self.items if i[2] >> 24 == 13 and i[2] & 0xFFFFFF > self.first_row()]
            if not on:
                return out
            self.raw_tap(on[0])
        self.fail('the list has no end')

    def first_row(self):
        return min((i[2] & 0xFFFFFF for i in self.items if i[2] >> 24 == 12), default=0)

    def check(self, when):
        """The pages and the flash agree with the model."""
        # what the phone is having deleted is hidden at once, and gone when nobody uses it any more
        self.hide_app()
        self.show_app()
        here = self.on_band(self.doomed)
        self.assertEqual(self.shown_list(), here, f'{when}: the local songs')
        for name, want in zip(self.NAMES, self.lists):
            have = [t for t in self.shown_list(name) if t not in self.unsure]
            self.assertEqual(have, [t for t in want if t in here and t not in self.unsure], f'{when}: {name}')
        for f in self.folders():
            for r in self.records(f):
                if r[:4] != bytes(4):
                    self.assertIn(
                        f'{f}/s{struct.unpack_from("<H", r, 8)[0]:03}.bin',
                        self.files,
                        f'{when}: {self.name_in(r)} is listed without its music'
                    )
        self.go(PLAYER)

    def build_pack(self, r, base):
        """A pack with some of its songs, maybe in another order, and maybe new ones."""
        songs = [t for t in base if r.random() < .8] or base[:1]
        r.random() < .4 and r.shuffle(songs)
        if r.random() < .5:
            self.made += 1
            songs.insert(r.randrange(len(songs) + 1), f'New {self.made}')
        return songs

    def music(self, title):
        return title, 'Artist ' + title, tone(300 + 100 * (sum(title.encode()) % 7), 3)

    def arrive(self, title):
        """A song from the phone: music first, then the record with size 0, the number of songs, and the size
        at last.
        """
        index = self.files.get(OWN + '/songs.bin', struct.pack('<4sHH8x48s', b'BPM1', 0, 512, b'Own'))
        songs = self.records(OWN)
        at = next((i for i, x in enumerate(songs) if x[:4] == bytes(4)), len(songs))
        new = pack([self.music(title)], first=at + 1)
        self.files[f'{OWN}/s{at + 1:03}.bin'] = new[f's{at + 1:03}.bin']
        body = [*songs[:at], new['songs.bin'][64:], *songs[at + 1:]]
        self.files[OWN + '/songs.bin'] = (
            index[:4] + struct.pack('<H', len(body)) + index[6:64] + b''.join(body)
        )

    def reply_of(self, h):
        usual = h.reply
        h.no = 0

        def reply(d):
            if d[0] & 3 == 3 and d[1] & 63 in (7, 9):
                h.stream = 'open' if d[1] & 63 == 7 else 'playing'
            if d[0] & 3 == 0 and d[1] & 63 == 7 and h.no:
                h.no -= 1
                h.signals.append((0, 7))
                return bytes([d[0] & 0xF0 | 3, 7, d[2], 0x31])
            return usual(d)

        h.reply = reply
        return h

    def session_with(self, seed, steps=70):
        r = random.Random(seed)
        self.lists, self.unsure, self.made, self.doing, self.base = [[], [], [], []], set(), 0, None, [
            f'Tone {i}' for i in range(1, 13)
        ]
        self.real_owner()
        self.install(730418301, pack([self.music(t) for t in self.base]))
        h = self.h = self.reply_of(Headphones())
        self.found = [(AIRPODS, h)]
        self.start_app()
        self.go(BLUETOOTH)
        self.press('Search')
        self.until(lambda: self.says('AirPods Pro'), 5000)
        self.press('AirPods Pro')
        self.until(lambda: self.says('Connected'), 15000)
        self.go(PLAYER)
        kinds = dict(
            phone=9, flash=3, tap=30, delete=9, add=12, remove=6, row=12, page=6, button=6, hide=6, leave=2,
            hold=8, packs=5, arrive=4, cut=4, restart=2, read=1, refuse=1, off=2, check=3, edit=8, set=5,
            wish=3
        )
        for k in os.environ.get('WITHOUT', '').split(','):
            kinds.pop(k, None)
        for _ in range(steps):
            what = r.choices(list(kinds), kinds.values())[0]
            try:
                note = self.one(what, r)
            except Exception as e:
                if not self.cut:
                    raise
                note = 'THE POWER IS GONE'
                self.after_the_cut()
            self.story.append((self.now, what, note))
            self.wait_or_cut(r.choice((0, 0, 1, 5, 30, 120, 400, 1500, 3500)))
        self.calm()

    def wait_or_cut(self, ms):
        try:
            self.wait(ms)
        except Exception:
            if not self.cut:
                raise
            self.story.append((self.now, 'while waiting', 'THE POWER IS GONE'))
            self.after_the_cut()

    def after_the_cut(self):
        doing, self.doing = self.doing, None
        files = dict(self.files)
        self.steps, self.cut = None, False
        self.setUp()
        self.files = files
        self.real_owner()
        h = self.h = self.reply_of(Headphones(paired=True))
        self.found = [(AIRPODS, h)]
        self.start_app()
        if doing and doing[0] == 'list':
            _, number, new = doing
            here = lambda l: [t for t in l if t in self.on_band() and t not in self.unsure]
            if here(self.shown_list(self.NAMES[number])) == here(new):
                self.lists[number] = new
        elif doing:  # the old playlist or the new one, both are fine
            kind, number, title = doing
            have = title in self.shown_list(self.NAMES[number])
            l = self.lists[number]
            if have and title not in l:
                l.append(title)
            if not have and title in l and title in self.on_band():
                l.remove(title)
        self.remembers('after a power cut')
        self.check('after a power cut')

    def remembers(self, why):
        """The player still knows the headphones, and by itself: wherever the power went, one of the files is
        whole.
        """
        self.go(BLUETOOTH)
        self.assertTrue(self.says('AirPods Pro'), f'{why}: {self.show()}')
        self.assertEqual(self.asked_band, 0, f'{why}: the band had to be asked')

    def one(self, what, r):
        if what in ('delete', 'add', 'remove', 'row', 'page', 'tap') and not self.shown:
            self.show_app()
        if what == 'tap':
            # AirPods break down with the first one
            actions = sorted({i[2] for i in self.items if i[2] and i[2] >> 24 not in (RESERVE, FORGET)})
            if actions:
                note = r.choice(actions)
                page = self.page
                self.tap(note)
                return page, hex(note)
        elif what == 'delete':
            self.go(SONG)
            seen = self.texts()[0]
            for _ in range(2):
                if self.says('Delete song') or self.says('Tap again'):
                    self.tap(25 << 24)
                    self.wait(r.choice((0, 5, 120, 700, 2500)))
            return seen
        elif what == 'phone':
            return self.phone_deletes(r)
        elif what == 'edit':
            return self.phone_changes_a_list(r)
        elif what == 'set':
            return self.phone_changes_a_setting(r)
        elif what == 'wish':
            return self.phone_has_a_wish(r)
        elif what == 'flash':
            self.slow = r.choice((0, 0, 15, 60))
            return self.slow
        elif what in ('add', 'remove'):
            self.go(SONG)
            seen = self.texts()[0]
            self.wait(r.choice((0, 5, 700, 2500)))
            found = [i[2] for i in self.items if i[2] and i[2] >> 24 == (23 if what == 'add' else 24)]
            if found:
                self.tap(r.choice(found))
            return seen
        elif what == 'row':
            which = r.randrange(5)
            self.go(LIBRARY)
            which and self.tap(22 << 24 | which - 1)
            self.wait(r.choice((0, 30, 700)))
            rows = [i for i in self.items if i[2] and i[2] >> 24 == 12]
            if not rows:
                return which, 'empty'
            row = r.choice(rows)
            box = row[1]
            title = [
                i[3]
                for i in self.items
                if i[0] == 'text' and box[1] <= i[1][1] and i[1][1] + i[1][3] <= box[1] + box[3]
            ][0]
            self.tap(row[2])
            if self.page == PLAYER and title.split()[0] in PREFIXES and not self.rd(self.lock(), 1)[0]:
                self.draw()
                if self.says('busy'):
                    return which, title, 'refused'
                self.expect = title
                self.assertEqual(
                    self.texts()[0], title, 'another song is on the page than the one that was tapped'
                )
            return which, title
        elif what == 'page':
            note = r.randrange(8)
            self.go(note)
            return note
        elif what == 'button' and self.up(0x17):
            self.expect = None
            note = r.choice((0x44, 0x46, 0x4B, 0x4C))
            self.button(note)
            return note
        elif what == 'hide':
            self.hide_app() if self.shown else self.show_app()
            return self.shown
        elif what == 'leave':
            [self.closed(c, 8) for c in sorted(self.up(), reverse=True)]
        elif what == 'hold':
            note = r.choice((1, 6, 20, 60, 100, 300))
            self.hold(note)
            return note
        elif what == 'packs':
            self.shown and self.hide_app()
            self.expect = None
            which = r.choice((0, 0, 0, 1, 1, 1, 2, 2, 2, 3))
            if which == 0:
                self.remove(730418299) if f'{MARKET}/730418299/songs.bin' in self.files else self.install(
                    730418299, pack([self.music(t) for t in ('Other 1', 'Tone 2', 'Other 2', 'Tone 5')])
                )
                note = 'the other pack'
            elif which == 3:
                self.remove(730418301)
                self.remove(730418299)
                self.files = {
                    n: b for n,
                    b in self.files.items() if not n.startswith(OWN + '/') or n in (
                        SETTINGS, PEER, VOLUMES, PLAYLISTS
                    )
                }
                note = 'no songs at all'
            else:
                songs = self.build_pack(r, [t for t in self.base])
                self.remove(730418301)
                self.install(730418301, pack([self.music(t) for t in songs]))
                note = songs
            r.random() < .5 and self.hold(r.choice((20, 300)))
            self.show_app()
            return note
        elif what == 'arrive':
            self.made += 1
            self.arrive(f'Direct {self.made}')
            return self.made
        elif what == 'cut':
            self.steps = r.randrange(12)
            return f'before change {self.steps}'
        elif what == 'restart':
            files = self.saved()
            self.steps = None
            self.setUp()
            self.files = files
            self.real_owner()
            h = self.h = self.reply_of(Headphones(paired=True))
            self.found = [(AIRPODS, h)]
            self.start_app()
            self.remembers('after a restart')
            self.check('after a restart')
        elif what == 'read':
            self.broke = 0
            self.fail_read = lambda name, at: '/s0' in name and self.broke == 0
        elif what == 'refuse':
            self.h.no = 1
        elif what == 'off':
            if self.power == 4:
                self.scan += 1
                self.tell(1, 0)
                self.switch_off()
            else:
                self.switch_on()
            return self.power
        elif what == 'check' and not self.rd(self.lock(), 1)[0]:
            self.check('in between')

    def plays_what_it_says(self, when):
        self.go(PLAYER)
        if self.says('Playing') and not self.rd(self.lock(), 1)[0]:
            self.assertEqual(
                self.texts()[0], self.sound, f'{when}: the page names another song than the one that plays'
            )

    def calm(self):
        self.story.append((self.now, 'calm', ''))
        h = self.h
        self.steps = self.fail_read = None
        h.no = 0
        self.expect = None
        self.phone_asks += 1
        self.slow = 0
        if self.power != 4:
            self.switch_on()
        self.wait(400)
        self.shown and self.hide_app()
        self.on_band() or self.install(730418301, pack([self.music(t) for t in self.base]))
        self.show_app()
        self.wait(24000)
        self.doomed = {}
        self.check('at the end')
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
        for n, (name, want) in enumerate(zip((None,) + self.NAMES, [self.on_band()] + self.lists)):
            want = [t for t in want if t in self.on_band() and t not in self.unsure]
            if not want:
                continue
            self.shown_list(name)
            while self.first_row() > 0 and any(
                i[2] >> 24 == 13 and i[2] & 0xFFFFFF < self.first_row() for i in self.items
            ):
                self.raw_tap(min(i[2] for i in self.items if i[2] >> 24 == 13))
            title = self.titles()[0]
            self.press(title)
            self.expect = title
            self.plays(h, f'{title} from {name}', 1700)
            self.plays_what_it_says(name)
        self.finish()


PREFIXES = ('Tone', 'New', 'Other', 'Direct', 'Song')


def sessions(first, count):
    """Runs random sessions in this process; prints one line for each."""
    Keeper.setUpClass()
    bad = 0
    for seed in range(first, first + count):
        t = Keeper()
        t.setUp()
        start = time.monotonic()
        try:
            t.session_with(seed)
            print(f'ok   random session {seed} ({time.monotonic() - start:.0f} s)', flush=True)
        except Exception as e:
            text = str(e).split(' : ')[-1] if ' : ' in str(e) else str(e).splitlines()[0] if str(e) else ''
            bad += 1
            print(
                f'FAIL random session {seed}: {type(e).__name__} {str(e).splitlines()[0][:200] if str(e) else ""} | {text[:240]}\n     last: {t.story[-12:]}',
                flush=True
            )
            if '--seed' in sys.argv:
                import traceback
                traceback.print_exc()
        if '--seed' in sys.argv:
            print('\n'.join(map(str, t.story)))
    return bad


def load_tests(loader, tests, pattern):
    return unittest.TestSuite(Lists(n) for n in sorted(vars(Lists)) if n.startswith('test_'))


if __name__ == '__main__':
    if sys.argv[1:2] == ['--seed']:
        sys.exit(sessions(int(sys.argv[2]), 1))
    if sys.argv[1:2] == ['--sessions']:
        sys.exit(sessions(int(sys.argv[2]), int(sys.argv[3])))
    if len(sys.argv) > 1 and not sys.argv[1].isdigit():
        unittest.main()
    from concurrent.futures import ThreadPoolExecutor
    for hertz in (300, 400, 500, 600, 700, 800, 900):
        for seconds in (3, 8, 30):
            tone(hertz, seconds)
    wanted = int(sys.argv[1]) if len(sys.argv) > 1 else 48
    each = 4
    jobs = [['Lists.' + n] for n in sorted(vars(Lists)) if n.startswith('test_')] + [
        ['--sessions', str(s), str(min(each, wanted + 1 - s))] for s in range(1, wanted + 1, each)
    ]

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
                    f'{"ok  " if r.returncode == 0 else "FAIL"} {job[0][11:].replace("_", " ")} ({t:.0f} s)'
                )
                r.returncode and print(r.stderr[-2500:])
    sys.exit(bad)
