#!/usr/bin/env python3
"""The whole music player on a PC: pages, rules, song files and the Bluetooth module under it.

Same machine as band10_module_bench.py (the packaged module and the band's own firmware code in Unicorn, simulated
headphones). The pages are read as the plain data the player hands to the graphics layer, and a tap goes to whatever
lies under the text. The graphics layer itself needs the emulator. Songs are generated tones.
"""
import os, random, struct, subprocess, sys, time, unittest
from pathlib import Path
from types import SimpleNamespace

HERE = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))
import band10_module_bench as bench
from band10_module_bench import *

MARKET, OWN, ICONS = '/data/app/watchface/market', '/data/band_player', '/data/canopus/m.bandtune'
SETTINGS, PEER, VOLUMES, PLAYLISTS = (
    f'{OWN}/{name}.bin' for name in ('settings', 'headphones', 'volume', 'lists')
)
OLD_PLAYLISTS = '/data/band_player_lists.bin'  # before version 1.0
SCENE, FOLDER, ENTRY = 0x200DD000, 0x200DF000, 0x200DF100
LIBRARY, LIST, PLAYER, SONG, TIME, SOUND, BLUETOOTH, INFO = PAGES = range(8)
LISTS = ('Liked', 'List 1', 'List 2', 'List 3')
# The icon of each play order, in the order in which a tap goes through them.
ORDERS = {
    'in_order.bin': 'In order',
    'repeat_all.bin': 'Repeat all',
    'repeat_one.bin': 'Repeat one',
    'shuffle.bin': 'Shuffle'
}
RESERVE, FORGET = 27, 28  # the cards "Kept ready" and "Delete all" in the number of an item
STATFS = 0x0C3959F4
STORAGE = 0x2008EAD4  # the lock of the band's storage: 1 while it is free
OPENDIR, READDIR, CLOSEDIR = 0x0C112E18, 0x0C112E78, 0x0C112E50
FSYNC, MKDIR = 0x0C395B0E, 0x0C3953C0


def tone(hertz, seconds):
    """Plain MP3 frames, 320 kbit/s, no tags."""
    path = bench.OUT / f'tone-{hertz}-{seconds}.mp3'
    if not path.exists():
        bench.OUT.mkdir(parents=True, exist_ok=True)
        part = path.with_suffix(f'.{os.getpid()}.mp3')
        subprocess.run(
            [
                'ffmpeg', '-hide_banner', '-loglevel', 'error', '-y', '-f', 'lavfi', '-i',
                f'sine={hertz}:d={seconds}:r=44100', '-ac', '2', '-c:a', 'libmp3lame', '-b:a', '320k',
                '-write_xing', '0', '-id3v2_version', '0', '-map_metadata', '-1', str(part)
            ],
            check=True
        )
        part.rename(path)
    return path.read_bytes()


def frames_in(packet):
    n, body = packet[12] & 15, packet[13:]
    size = len(body) // n
    return [body[i:i + size] for i in range(0, len(body), size)]


# the tones never look like that
def is_silence(frame):
    return len(set(frame[12:])) < 12


def frames_of(mp3):
    """Offsets of the frames of an MPEG 1 layer III file at 44.1 kHz."""
    at, out = 0, []
    while at + 4 <= len(mp3):
        assert mp3[at] == 0xFF and mp3[at + 1] & 0xFE == 0xFA, (at, mp3[at:at + 4].hex())
        rate = (0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320)[mp3[at + 2] >> 4]
        out.append(at)
        at += 144000 * rate // 44100 + (mp3[at + 2] >> 1 & 1)
    return out


def pack(songs, name='Tones', first=1):
    """The files of a song pack as `band_player_core::library` describes them; songs are (title, artist, mp3).
    """
    files, records = {}, b''
    for n, (title, artist, mp3) in enumerate(songs, first):
        at = frames_of(mp3)
        seek = [at[min(len(at) - 1, -(-i * len(at) // 64))] for i in range(64)]
        records += struct.pack(
            '<IIHHI16x96s96s32x64I', len(mp3), len(at) * 1152000 // 44100, n, 0, 0, title.encode(),
            artist.encode(), *seek
        )
        files[f's{n:03}.bin'] = mp3
    return {
        'songs.bin': struct.pack('<4sHH8x48s', b'BPM1', len(songs), 512, name.encode()) + records, **files
    }


class PlayerMachine(bench.Module):
    LIMIT = 60000000
    # what `icons.ok` holds once all icons are written. Writing them takes a while here, so that is left out
    stamp = None

    @classmethod
    def setUpClass(cls):
        super().setUpClass()
        note = bench.OUT / f'icons-{hashlib.sha256(bench.PACKAGE.read_bytes()).hexdigest()[:16]}'
        if not note.exists():
            one = cls()
            one.setUp()
            one.files.clear()
            one.assertEqual(one.call('canopus_mod_activate', CTX), 0)
            part = note.with_suffix(f'.{os.getpid()}')
            part.write_bytes(one.files[f'{ICONS}/icons.ok'])
            part.replace(note)
        cls.stamp = note.read_bytes()

    def setUp(self):
        super().setUp()
        self.files = {f'{ICONS}/icons.ok': self.stamp} if self.stamp else {}
        self.folder = []
        self.title = ''
        self.page, self.shown, self.items, self.goes = LIBRARY, False, [], []
        self.opened = []
        self.played = []
        self.uc.mem_write(STORAGE, b'\1\0')
        self.trouble = []
        self.busy_until = self.pretend_until = 0
        self.core_lock = next(v for k, v in self.symbols.items() if k.endswith('CORE_LOCK'))
        self.held, = (v for k, v in self.symbols.items() if k.endswith('5pages4HELD'))
        for a, fn in (
            (OPENDIR, self.f_opendir), (READDIR, self.f_readdir), (CLOSEDIR, lambda: 0),
            (STATFS, self.f_statfs), (FSYNC, lambda: 0), (MKDIR, lambda: 0)
        ):
            self.hook(a, fn)

        def find(name):
            hits = {v & ~1 for k, v in self.symbols.items() if k.endswith(f'player_ui{len(name)}{name}')}
            self.assertEqual(
                len(hits), 1, (name, [k for k in self.symbols if 'player_ui' in k and name in k])
            )
            return hits.pop()

        self.fn = {n: find(n) for n in ('build', 'tap', 'visible')}
        self.turns = 0  # is the screen on?
        self.hook(0x0C472B20, lambda: 2 if self.shown else 0)

        def turned():
            self.turns += 1
            return 0

        for name, answer in (('publish', lambda: 0), ('refresh', lambda: 0), ('show_from_mark', turned)):
            hits = [
                v & ~1 for k,
                v in self.symbols.items() if 'pages' in k and f'{len(name)}{name}' in k and 'player_ui' not in k
            ]
            for a in set(hits):
                self.hook(a, answer)
        # The song after the one that plays is opened early. Whichever was opened last is the one that starts.
        starts, = {v & ~1 for k, v in self.symbols.items() if 'audio_stream' in k and k.endswith('4play')}
        self.uc.hook_add(
            UC_HOOK_CODE,
            lambda *_: self.begins(next(n for n in reversed(self.opened) if '/s0' in n)),
            None,
            starts,
            starts
        )

    # --- the core is taken for a while; it is free again in time also for a tap that waits for it
    held_until = 0

    def hold(self, ms):
        self.held_until = self.pretend_until = self.now + ms
        self.uc.mem_write(self.lock(), b'\1')
        self.at(ms, self.let_go)

    def let_go(self):
        if self.now >= self.held_until:
            self.uc.mem_write(self.lock(), b'\0')

    def time_sleep_ms(self):
        self.held_until and self.let_go()
        self.assertFalse(
            self.rd(self.lock(), 1)[0] and self.now > self.pretend_until,
            'the page sleeps while it holds the core'
        )
        self.assertEqual(self.rd(self.held, 1), b'\1', 'the page sleeps, and its own timers may call it')
        self.nap(self.r(1))
        self.held_until and self.let_go()
        return 0

    # --- the storage: one lock for all files, and another task may hold it for a second
    FILES = frozenset(
        (
            0x0C39547C, 0x0C394D10, 0x0C3955DC, 0x0C395AC6, 0x0C395374, 0x0C395AA8, 0x0C39561C, OPENDIR,
            READDIR, CLOSEDIR, STATFS, FSYNC, MKDIR
        )
    )
    core_lock = None

    def hook(self, address, fn):
        """The look at the storage is a part of the hook: only the first one at an address runs, because it
        goes on elsewhere.
        """
        return super().hook(
            address, (lambda: (self.uses_storage(address), fn())[1]) if address in self.FILES else fn
        )

    def storage_is_busy(self):
        return struct.unpack('<h', self.rd(STORAGE, 2))[0] < 1

    def storage_busy(self, ms):
        self.busy_until = self.now + ms
        self.uc.mem_write(STORAGE, b'\0\0')
        self.at(ms, lambda: self.now >= self.busy_until and self.uc.mem_write(STORAGE, b'\1\0'))

    def lock(self):
        return self.core_lock

    def finish(self):
        super().finish()
        self.assertEqual(self.trouble[:3], [])

    def uses_storage(self, at):
        """The Bluetooth task never waits for the storage while music flows or is about to, and the page never uses it while the music needs the core.
        When headphones are being called, that task reads their volume from a small file; there is no music then."""
        # still being set up
        if not self.core_lock:
            return
        self.uses = getattr(self, 'uses', 0) + 1
        name = (
            self.string(self.r(0)).decode('latin1')
            if at == 0x0C39547C
            else self.opened[-1]
            if self.opened
            else ''
        )
        calling = name in (VOLUMES, VOLUMES[:-3] + "tmp") and not any(
            h.media and self.now - h.media[-1][0] < 1000 for _, h in self.found
        )
        if self.owner:
            self.storage_is_busy() and not calling and self.trouble.append(
                f'the Bluetooth task waits for the storage ({at:#x})'
            )
        elif self.rd(self.lock(), 1)[0] and self.now > self.pretend_until and any(
            h.stream == 'playing' for _, h in self.found
        ):
            self.trouble.append(f'the page holds the core while it uses a file ({at:#x})')

    # --- song packs: one folder each
    def install(self, number, files):
        self.files.update({f'{MARKET}/{number}/{n}': b for n, b in files.items()})

    disk = 380 * 1000 * 1000

    def f_statfs(self):
        self.assertEqual(self.string(self.r(0)).decode(), '/data')
        free = self.disk - sum(map(len, self.files.values()))
        self.uc.mem_write(
            self.r(1), struct.pack('<4I6Q', 0, 0, 4096, 0, self.disk // 4096, 0, free // 4096, 0, 0, 0)
        )
        return 0

    def remove(self, number):
        self.files = {n: b for n, b in self.files.items() if not n.startswith(f'{MARKET}/{number}/')}

    def tones(self, count=3, seconds=3, number=730418301):
        self.install(
            number,
            pack([(f'Tone {i + 1}', f'Artist {i + 1}', tone(300 + 100 * i, seconds)) for i in range(count)])
        )

    def f_opendir(self):
        folder = self.string(self.r(0)).decode()
        inside = sorted({n[len(folder) + 1:].split('/')[0] for n in self.files if n.startswith(folder + '/')})
        if folder != MARKET and not inside:
            return 0
        self.folder = ['.', '..', *(['1209', 'notes.txt'] if folder == MARKET else []), *reversed(inside)]
        return FOLDER

    def f_readdir(self):
        if not self.folder:
            return 0
        self.uc.mem_write(ENTRY, b'\4' + self.folder.pop(0).encode() + b'\0')
        return ENTRY

    def begins(self, name):
        self.played.append(name)

    def f_open(self):
        self.opened.append(self.string(self.r(0)).decode())
        return super().f_open()

    stuck = None  # this file cannot be deleted

    def f_unlink(self):
        return -1 & 0xFFFFFFFF if self.string(self.r(0)).decode() == self.stuck else super().f_unlink()

    # --- pages
    def draw(self):
        self.raw(self.fn['build'], self.page, SCENE)
        b = self.rd(SCENE, 5780)
        self.mark, = struct.unpack_from('<h', b, 5776)
        at, size = struct.unpack_from('<2H', b, 5768)
        self.title = b[2692 + at:2692 + at + size].decode()
        count, = struct.unpack_from('<I', b, 2688)
        self.assertEqual(b[5774], 0, 'the page does not fit into its scene')
        text = lambda at: b[2692 + at[0]:2692 + at[0] + at[1]].decode()
        self.items, self.rims = [], []
        for i in range(count):
            kind, x, y, w, h = struct.unpack_from('<I4h', b, 28 * i)
            at = 28 * i + 12
            if kind == 0:
                action, rim = struct.unpack_from('<2I', b, at + 8)
                self.items.append(('box', (x, y, w, h), action, None))
                if rim:
                    self.rims.append((x, y, w, h))
            elif kind == 1:
                self.items.append(('text', (x, y, w, h), 0, text(struct.unpack_from('<2H', b, at))))
            else:
                self.items.append(
                    (
                        'image',
                        (x, y, w, h),
                        struct.unpack_from('<I', b, at + 4)[0],
                        text(struct.unpack_from('<2H', b, at))
                    )
                )

    def tick(self, round):
        if self.shown and round == self.round:
            self.draw()
            self.at(500, lambda: self.tick(round), page=True)

    def show_app(self, page=LIBRARY):
        self.page, self.shown, self.round = page, True, getattr(self, 'round', 0) + 1
        self.raw(self.fn['visible'], 1)
        self.tick(self.round)

    def hide_app(self):
        self.shown = False
        self.raw(self.fn['visible'], 0)

    def start_app(self):
        self.assertEqual(self.call('canopus_mod_activate', CTX), 0)
        self.show_app()

    def texts(self):
        return [i[3] for i in self.items if i[0] == 'text']

    def says(self, *words):
        return all(any(w in t for t in [self.title, *self.texts()]) for w in words)

    def rimmed(self):
        """What the buttons with a blue rim are called: a playlist, a song."""
        names = []
        for x, y, w, h in self.rims:
            on_it = lambda a: x <= a[0] and y <= a[1] and a[0] + a[2] <= x + w and a[1] + a[3] <= y + h
            texts = [i[3] for i in self.items if i[0] == 'text' and on_it(i[1])]
            names.append(texts[-1 if w < 100 else 0])  # on a playlist its number of songs comes first
        return names

    def go(self, page):
        self.page = page
        self.draw()

    def press(self, label):
        """Taps the middle of the text or picture; whatever button lies on top there gets it."""
        self.draw()
        hits = [
            i
            for i in self.items
            if i[3] is not None and (i[3].startswith(label) or i[0] == 'image' and i[3].endswith(label))
        ]
        self.assertTrue(hits, f'no "{label}" on page {self.page}: {self.texts()}')
        # a card of the list, if there is one, and not the strip on top of the library
        x, y, w, h = next((i for i in hits if i[1][0] == 24), hits[0])[1]
        x, y = x + w // 2, y + h // 2
        button = next(
            (
                i
                for i in reversed(self.items)
                if i[2] and i[1][0] <= x < i[1][0] + i[1][2] and i[1][1] <= y < i[1][1] + i[1][3]
            ),
            None
        )
        self.assertIsNotNone(button, f'"{label}" is not a button')
        self.tap(button[2])

    def tap(self, action):
        moves = self.raw(self.fn['tap'], self.page, action)
        to = self.r(1)
        if moves:
            back = to == LIBRARY or (self.page, to) == (PLAYER, LIST)
            self.assertTrue(back or to > self.page, f'page {self.page} cannot open {to}')
            self.page = to
        self.draw()

    def shows(self, icon):
        return any(i[0] == 'image' and i[3].endswith('/' + icon) for i in self.items)

    def play_pause(self):
        self.go(PLAYER)
        self.press('/pause.bin' if self.shows('pause.bin') else '/play.bin')

    def order_of(self):
        return next(name for icon, name in ORDERS.items() if self.shows(icon))

    def press_order(self, times=1):
        [self.press(next('/' + icon for icon in ORDERS if self.shows(icon))) for _ in range(times)]

    # --- the phone: AstroBox with the plugin. Every message is dealt with on the page's task, whatever is on
    # the screen
    LETTER = 0x200DB000

    def tell_player(self, message):
        self.assertLessEqual(len(message), 480)
        self.uc.mem_write(self.LETTER, message)
        self.said = []
        self.raw(self.listener & ~1, CTX, 2, self.LETTER, len(message), 0)
        return self.said

    def ask_player(self, message):
        said = self.tell_player(message)
        self.assertEqual(
            [(a[0], a[1]) for a in said], [(message[0] | 0x80, message[1])], 'one answer to one question'
        )
        return said[0]

    def ask(self, kind, a=0, b=0, rest=b''):
        """One question with a number of its own; the answer says what it was about."""
        self.asked_number = getattr(self, 'asked_number', 0) + 1 & 255
        return self.ask_player(bytes([kind, self.asked_number, a, b]) + rest)

    def refusal(self, answer):
        """None, or the status and why: 10 and a number of `wire::Trouble` if it is not possible now."""
        return (answer[2], struct.unpack_from('<i', answer, 4)[0]) if answer[2] else None

    def link(self, answer, at):
        connection, searching, _, trouble = struct.unpack_from('<3Bi', answer, at)
        name = ('away', 'connecting', 'connected', 'failed', 'off')[connection]
        return SimpleNamespace(connection=name, searching=bool(searching), trouble=trouble)

    def phone_sees(self, answer=None):
        """How the player is set."""
        a = answer or self.ask(3)
        self.assertIsNone(self.refusal(a))
        volume, quality, joint, reserve, sleep, *orders, q, j, queue, plays, song, edition = struct.unpack_from(
            '<3BHB5B4BQB', a, 4
        )
        self.assertEqual(len(a), 35)
        return SimpleNamespace(
            volume=None if volume == 255 else volume, quality=quality, joint=bool(joint), reserve=reserve,
            sleep=sleep, orders=orders, agreed=(q, bool(j)) if q else None, queue=queue, plays=bool(plays),
            song=song, edition=edition, link=self.link(a, 28)
        )

    VOLUME, QUALITY, JOINT, KEPT_READY, ORDER, SLEEP = range(1, 7)

    def phone_sets(self, what, value, which=0):
        return self.phone_sees(self.ask(0x20, what, which, struct.pack('<I', value)))

    def phone_lists(self, answer=None):
        """The headphones: (name, what they are, signal), and the connection."""
        a = answer or self.ask(4)
        self.assertIsNone(self.refusal(a))
        out, p = [], 12
        for _ in range(a[11]):
            what, signal, n = struct.unpack_from('<BbB', a, p + 6)
            words = [w for bit, w in ((1, 'paired'), (2, 'last'), (4, 'active')) if what & bit]
            out.append((a[p + 9:p + 9 + n].decode(), ' '.join(words), signal, a[p:p + 6]))
            p += 9 + n
        self.assertEqual(p, len(a))
        return out, self.link(a, 4)

    SEARCH, STOP_SEARCH, CONNECT, DISCONNECT, PAIR_AGAIN, UNPAIR = range(1, 7)

    def phone_wishes(self, what, address=bytes(6)):
        return self.phone_lists(self.ask(0x22, what, 0, address))

    def keys(self):
        """What the phone calls the songs in playlists, by their titles."""
        return {title: key for title, _, _, key in self.all_songs()}

    def playlist(self, number, answer=None):
        """The keys in a playlist, as the phone reads them: part after part."""
        out, songs = [], 1
        while len(out) < songs:
            a = answer or self.ask(5, number, 0, struct.pack('<H', len(out)))
            answer = None
            self.assertIsNone(self.refusal(a))
            which, songs, first, count = struct.unpack_from('<BHHB', a, 4)
            self.assertEqual((which, first, len(a)), (number, len(out), 10 + 8 * count))
            out += struct.unpack_from(f'<{count}Q', a, 10)
            if not count:
                break
        self.assertEqual(len(out), songs)
        return out

    TAKE_OUT, PUT_IN, MOVE = range(3)

    def phone_edits(self, number, how, keys, to=0):
        return self.ask(0x21, number, how, struct.pack(f'<H{len(keys)}Q', to, *keys))

    def marks(self):
        """The songs on the band as the phone sees them: (title, mark, whether it was sent directly)."""
        return [song[:3] for song in self.all_songs()]

    def all_songs(self):
        """The same with the key of each song."""
        out, at = [], 0
        while True:
            a = self.ask_player(struct.pack('<BBH', 2, at & 255, at))
            self.assertEqual(a[2], 0)
            songs, first, count = struct.unpack_from('<HHB', a, 4)
            p = 9
            self.assertEqual(first, at)
            for _ in range(count):
                mark, length, size, own, n = struct.unpack_from('<IIIBB', a, p)
                title = a[p + 14:p + 14 + n]
                p += 14 + n
                artist = a[p + 1:p + 1 + a[p]]
                p += 1 + a[p]
                key = 0xCBF29CE484222325
                for byte in struct.pack('<II', size, length) + title.ljust(96, b'\0') + artist.ljust(96, b'\0'):
                    key = (key ^ byte) * 0x100000001B3 & (1 << 64) - 1
                out.append((title.decode(), mark, bool(own), key))
            at += count
            if at >= songs or not count:
                self.assertEqual((len(out), p), (songs, len(a)))
                return out

    # status, value, free KiB
    def ask_to_delete(self, marks):
        a = self.ask_player(struct.pack(f'<4B{len(marks)}I', 0x14, 77, len(marks), 0, *marks))
        return a[2], *struct.unpack_from('<2I', a, 4)

    def delete_by_phone(self, *titles, every=300, tries=40):
        """Ticks these songs and deletes them the way the plugin does: it asks again until none is left."""
        marks = [m for t, m, _ in self.marks() if t in titles]
        self.assertGreaterEqual(len(marks), len(titles))
        self.asked_times = 0
        while True:
            status, left, _ = self.ask_to_delete(marks)
            self.asked_times += 1
            self.assertEqual(status, 0, f'error {left}')
            if not left:
                return
            self.assertLess(self.asked_times, tries, f'{left} songs are never let go')
            self.wait(every)

    phone_asks = 0

    def ask_until_gone(self, marks, done=lambda: None, mine=None, tries=0):
        """The same beside everything else that happens. Whoever chooses other songs meanwhile gives these up.
        """
        if mine is None:
            self.phone_asks = mine = self.phone_asks + 1
        if mine != self.phone_asks:
            return
        status, left, _ = self.ask_to_delete(marks)
        self.assertEqual(status, 0, f'error {left}')
        if not left:
            done()
            return
        self.assertLess(tries, 40, f'{left} of {len(marks)} songs are never let go')
        self.at(300, lambda: self.ask_until_gone(marks, done, mine, tries + 1), page=True)

    # --- shortcuts
    # what the switch "Kept ready" says: 0 s as it comes, 1: half a second, 2: a second. AirPods break down
    # with that, so then the headphones are others
    kept = 0

    def session(self, headphones=None, songs=3, seconds=3):
        """Songs installed, headphones found and connected, nothing playing yet."""
        self.tones(songs, seconds)
        h = headphones or Headphones()
        h.clock = lambda: self.now
        self.found = [(AIRPODS, h)]
        self.start_app()
        self.go(BLUETOOTH)
        self.press('Search')
        self.until(lambda: self.says('AirPods Pro'), 5000, 'the headphones')
        self.press('AirPods Pro')
        self.until(lambda: self.says('Connected'), 15000, 'the connection')
        if self.kept:
            h.room = None
            self.go(SOUND)
            [self.press('Kept ready') for _ in range(self.kept)]
        self.go(PLAYER)
        return h

    def until_heard(self, h, packets=60, ms=8000):
        want = len(h.heard) + packets
        self.until(lambda: len(h.heard) >= want, ms, 'music')

    def names(self):
        return [int(n[-7:-4]) for n in self.played if '/s0' in n]

    def listen(self, h):
        """The holes somebody hears whose headphones sound from the first packet after a START on, and the
        sound in store now. A pause empties them.
        """
        end, holes, per = None, [], 5 * 128 / 44.1
        for n, (at, _) in enumerate(h.heard):
            if end is None or n in h.begun:
                end = at
            if at > end:
                holes.append(round(at - end))
                end = at
            end += per
        return holes, end - h.heard[-1][0]

    def sounded(self, h):
        """The frames of sound between each START and the pause after it that had their time to be heard:
        (when the first one sounded, frames). The rest is thrown away.
        """
        out, per, turns = [], 128 / 44.1, h.turns + [('now', self.now, len(h.heard))]
        for (what, _, first), (_, until, last) in zip(turns, turns[1:]):
            part = h.heard[first:last]
            if what == 'start' and part:
                out.append(
                    (
                        part[0][0],
                        [f for _, d in part for f in frames_in(d)][:max(0, round((until - part[0][0]) / per))]
                    )
                )
        return out

    def music_ms(self, h):
        return [round(sum(not is_silence(f) for f in fs) * 128 / 44.1) for _, fs in self.sounded(h)]

    def file_number(self):
        return next((int(n[-7:-4]) for n in reversed(self.played) if '/s0' in n), None)

    def longest_pause(self, h, since=0):
        t = [a for a, _ in h.heard[since:]]
        return max(b - a for a, b in zip(t, t[1:]))

    def show(self):
        return f'page {self.page}, {self.title}: ' + ' | '.join(self.texts())


class Player(PlayerMachine):
    def test_without_songs_it_says_what_to_do(self):
        self.start_app()
        self.assertTrue(self.says('No songs yet', 'BandTune plugin'), self.show())
        self.assertEqual(self.sent and [c for c, _, _ in self.sent if c in (30, 89)], [])
        self.finish()

    def test_first_use_leads_to_the_headphones(self):
        self.tones()
        h = Headphones()
        self.found = [(AIRPODS, h)]
        self.start_app()
        self.assertTrue(self.says('Tone 1', 'Artist 1'), self.show())
        self.press('Tone 1')
        self.assertEqual(self.page, BLUETOOTH)
        self.play_pause()
        self.assertEqual(self.page, BLUETOOTH)
        self.press('Search')
        self.until(lambda: self.says('AirPods Pro'), 5000)
        self.press('AirPods Pro')
        self.until(lambda: self.says('Connected'), 15000)
        self.assertEqual(h.heard, [])
        self.play_pause()
        self.until_heard(h)
        self.assertEqual(self.file_number(), 1)
        self.finish()

    def test_songs_follow_each_other_without_a_hand_and_with_the_screen_off(self):
        h = self.session()
        self.play_pause()
        self.until_heard(h)
        self.hide_app()
        self.until(lambda: h.stream == 'open' and len(h.heard) > 500, 20000, 'the end of the list')
        self.assertEqual([n[-7:-4] for n in self.played if '/s0' in n], ['001', '002', '003'])
        self.assertLess(self.longest_pause(h), 150, 'a hole between songs')
        self.assertAlmostEqual(len(frames(h)) * 128 / 44100, 9, delta=.8)
        self.assertEqual([s for k, s in h.signals if k == 0 and s in (7, 9)], [7, 9])
        self.show_app()
        self.assertTrue(self.says('Tone 1'))
        self.finish()

    def test_pause_and_go_on_at_the_same_place(self):
        h = self.session(seconds=8)
        self.play_pause()
        self.wait(4000)
        self.play_pause()
        self.until(lambda: h.stream == 'open', 300, 'silence')
        self.assertTrue(self.says('Paused', '0:0'), self.show())
        at = self.now
        self.wait(30000)
        before = len(h.heard)
        seeks = len(self.fds)
        self.play_pause()
        self.until_heard(h)
        name, place = next(v for k, v in list(self.fds.items())[seeks:] if '/s0' in v[0])
        self.finish()
        self.assertTrue(name.endswith('s001.bin'))
        start = next(o for o in reversed(self.seeks) if o)
        self.assertAlmostEqual(start / 40000, 3.7, delta=.6)

    def f_seek(self):
        r = super().f_seek()
        self.seeks = getattr(self, 'seeks', []) + [r if '/s0' in self.fds[self.r(0)][0] else 0]
        return r

    def control(self, d):
        cid = max((c for c, v in self.channels.items() if v[0] == 0x17 and v[3]), default=None)
        if cid is not None:
            self.event(cid, 7, struct.pack('<HHHH', 4 + len(d), 4, cid, 0) + d)
            self.wait(60)

    def louder(self):
        self.tap(11 << 24)

    def button(self, code):
        [self.control(bytes([0x20, 0x11, 0x0E, 0, 0x48, 0x7C, code | up, 0])) for up in (0, 0x80)]

    def test_the_chosen_volume_is_kept(self):
        """Half at most for new headphones, later never louder than the last time."""
        h = Headphones(volume=127)
        self.session(h)
        self.assertEqual(h.volumes, [63])
        self.go(SOUND)
        for _ in range(4):
            self.louder()
            self.wait(200)
        chosen = h.volume
        self.assertGreater(chosen, 80)
        self.go(BLUETOOTH)
        self.press('Disconnect')
        self.wait(3000)
        h.volumes.clear()
        self.press('Reconnect')
        self.until(lambda: self.says('Connected'), 15000)
        self.wait(500)
        self.assertEqual(h.volumes, [])
        self.press('Disconnect')
        self.wait(3000)
        h.volume = 127
        self.press('Reconnect')
        self.until(lambda: self.says('Connected'), 15000)
        self.wait(500)
        self.assertEqual(h.volumes, [chosen])
        self.finish()

    def test_headphones_learn_whether_music_plays(self):
        """They ask like AirPods do. Taking one out while it is paused, or putting it in while it plays,
        changes nothing.
        """
        h = self.session(songs=2, seconds=30)
        told, usual = [], h.control_reply

        def reply(d):
            if d[0] & 2 and d[9:10] == b'\x31' and d[13] == 1:
                told.append((d[3], d[14]))
                d[3] == 13 and self.at(5, watch)
            return usual(d)

        def watch():
            self.control(bytes([0x50, 0x11, 0x0E, 3, 0x48, 0, 0, 0x19, 0x58, 0x31, 0, 0, 5, 1, 0, 0, 0, 0]))

        h.control_reply = reply
        watch()
        self.wait(50)
        self.assertEqual(told, [(15, 0)])
        self.play_pause()
        self.until_heard(h)
        self.assertEqual(told[1:], [(13, 1), (15, 1)])
        self.button(0x44)
        self.wait(500)
        self.assertTrue(self.says('Playing'), self.show())
        self.button(0x46)
        self.wait(500)
        self.assertEqual((h.stream, told[3:]), ('open', [(13, 2), (15, 2)]))
        self.button(0x46)
        self.wait(1000)
        self.assertTrue(self.says('Paused'), self.show())
        self.assertEqual(h.stream, 'open')
        self.button(0x44)
        self.until_heard(h)
        self.finish()

    def test_buttons_on_the_headphones(self):
        h = self.session(seconds=8)
        self.play_pause()
        self.until_heard(h)
        button = self.button
        button(0x46)
        self.until(lambda: h.stream == 'open', 500, 'the pause')
        self.wait(3000)
        button(0x44)
        self.until_heard(h)
        self.assertEqual(self.file_number(), 1)
        button(0x4B)
        self.until_heard(h)
        self.assertEqual(self.file_number(), 2)
        button(0x4C)
        self.until_heard(h)
        self.assertEqual(self.file_number(), 1)
        self.finish()

    def test_skipping_fast_neither_breaks_nor_piles_up(self):
        h = self.session(songs=5, seconds=8)
        self.play_pause()
        self.until_heard(h)
        for wait in (400, 30, 0, 0, 120, 0, 700, 15, 5, 300):
            self.press('/next.bin')
            self.wait(wait)
        self.until_heard(h, 100)
        self.assertTrue(self.says('Playing'), self.show())
        t0 = h.heard[0][0]
        music = len(frames(h)) * 128 / 44.1
        self.assertLess(self.listen(h)[1], 260, 'delay piles up in the headphones')
        self.assertEqual(self.file_number(), 1)
        self.wait(4000)
        self.assertLess(self.listen(h)[1], 260)
        self.assertFalse(h.broke)
        self.finish()

    def test_ten_seconds_back_and_forward(self):
        h = self.session(songs=2, seconds=30)
        self.play_pause()
        self.wait(3000)
        self.go(TIME)
        self.press('+10')
        self.wait(1500)
        self.press('+10')
        self.wait(1500)
        self.assertTrue(self.says('0:2'), self.show())
        self.press('-10')
        self.wait(1000)
        self.assertTrue(self.says('0:1'), self.show())
        self.press('+10')
        self.wait(300)
        self.press('+10')
        self.until_heard(h)
        self.assertEqual(self.file_number(), 2)
        self.finish()

    def test_headphones_vanish_and_come_back(self):
        h = self.session(seconds=8)
        self.play_pause()
        self.wait(3500)
        for c in sorted((c for c, v in self.channels.items() if v[3]), reverse=True):
            self.closed(c, 8)
        self.wait(1500)
        self.assertTrue(self.says('Not connected'), self.show())
        self.play_pause()
        self.until_heard(h, ms=20000)
        start = next(o for o in reversed(self.seeks) if o)
        self.assertAlmostEqual(start / 40000, 3.2, delta=.7)
        self.finish()

    def test_play_calls_known_headphones(self):
        h = self.session()
        self.go(BLUETOOTH)
        self.press('Disconnect')
        self.until(lambda: not any(v[3] for v in self.channels.values()), 5000)
        self.wait(1500)
        self.play_pause()
        self.until_heard(h, ms=20000)
        self.finish()

    def test_unreachable_headphones_leave_it_paused(self):
        h = self.session()
        self.go(BLUETOOTH)
        self.press('Disconnect')
        self.wait(3000)
        h.answer = False
        self.play_pause()
        self.wait(40000)
        self.go(PLAYER)
        self.assertFalse(self.says('Playing'), self.show())
        h.answer = True
        self.play_pause()
        self.until_heard(h, ms=20000)
        self.finish()

    def test_a_broken_song_is_passed_over(self):
        h = self.session(songs=4)
        self.files[f'{MARKET}/730418301/s002.bin'] = bytes(9000)
        del self.files[f'{MARKET}/730418301/s003.bin']
        self.play_pause()
        self.until(lambda: self.file_number() == 4 and h.stream == 'open', 25000, 'the last song')
        self.finish()

    def test_nothing_but_broken_songs(self):
        h = self.session(songs=2)
        for n in (1, 2):
            self.files[f'{MARKET}/730418301/s00{n}.bin'] = b''
        self.play_pause()
        self.wait(5000)
        self.assertFalse(self.says('Playing'), self.show())
        self.assertEqual(h.heard, [])
        self.finish()

    def test_the_sleep_timer_ends_the_music(self):
        h = self.session(songs=2, seconds=30)
        self.go(TIME)
        self.press('Sleep timer')
        self.assertTrue(self.says('15 min'), self.show())
        self.play_pause()
        self.wait(2000)
        self.hide_app()
        self.now += 899000 - 2000
        self.wait(4000)
        self.assertEqual(h.stream, 'open')
        self.show_app(PLAYER)
        self.assertTrue(self.says('Paused'), self.show())
        self.finish()

    def test_another_quality_does_not_click(self):
        """The encoder goes on with another bitpool and keeps what it remembers of the sound. A new one with
        an empty memory would be a click of up to half the full volume.
        """
        h = self.session(songs=1, seconds=8)
        self.play_pause()
        self.until_heard(h, 90)
        for pool in (31, 39, 53):
            self.go(SOUND)
            self.press('Quality')
            self.wait(450)
            self.assertEqual(frames(h)[-1][2], pool)
        sbc = b''.join(f for _, d in h.media for f in frames_in(d))
        pcm = subprocess.run(
            ['ffmpeg', '-hide_banner', '-loglevel', 'error', '-f', 'sbc', '-i', '-', '-f', 's16le', '-'],
            input=sbc,
            capture_output=True,
            check=True
        ).stdout
        left = struct.unpack(f'<{len(pcm) // 2}h', pcm)[::2]
        begin = next(i for i, x in enumerate(left) if abs(x) > 1000) + 2000
        music = left[begin:-500]
        self.assertGreater(len(music), 44100)
        self.assertEqual({f[2] for _, d in h.media for f in frames_in(d)}, {31, 39, 53})
        # a pure tone has no corners: 37 here, and 632 with a new encoder
        bend = max(abs(a - 2 * b + c) for a, b, c in zip(music, music[1:], music[2:]))
        self.assertLess(bend, 250, 'a click')
        self.assertEqual(self.names(), [1])
        self.finish()

    def test_quality_changes_while_it_plays(self):
        h = self.session(seconds=30)
        self.play_pause()
        self.wait(1500)
        self.assertEqual(frames(h)[-1][2], 53)
        self.go(SOUND)
        self.press('Quality')
        self.wait(1400)
        self.assertEqual(frames(h)[-1][2], 31)
        self.assertLess(self.longest_pause(h), 150)
        self.finish()

    # --- the headphones get up to a second of music in advance, if the listener switches it on
    def reserve(self):
        self.go(INFO)
        t = self.texts()
        return [int(x) for x in t[t.index('Kept ready / least') + 1].replace(' ms', '').split(' / ')]

    def flood(self, h, since):
        t = [a for a, _ in h.media if a >= since]
        return max(sum(x <= y < x + 100 for y in t) for x in t)

    def test_a_second_of_music_lies_ready(self):
        """It comes little by little, so that nothing else has to wait. Then the band can stand still for 0.6
        s and nobody hears it.
        """
        self.kept = 2
        h = self.session(songs=2, seconds=30)
        self.play_pause()
        self.until_heard(h, 20)
        self.wait(700)
        now = self.reserve()
        self.assertEqual(len(now), 1, 'no least before it was full')
        self.assertTrue(200 < now[0] < 500, now)
        self.wait(2600)
        now, least = self.reserve()
        self.assertTrue(985 <= now <= 1030 and least >= 900, (now, least))
        self.assertLessEqual(self.flood(h, h.heard[60][0]), 11, 'a flood of packets')
        self.assertAlmostEqual(self.listen(h)[1], 1160, delta=60)
        starts = h.signals.count((0, 7))
        self.at(0, lambda: setattr(self, 'now', self.now + 600))
        since = self.now + 600
        self.wait(800)
        now, least = self.reserve()
        self.assertTrue(350 < least < 420 and now < 550, (now, least))
        self.assertLessEqual(self.flood(h, since + 5), 16, 'the debt is paid little by little')
        self.wait(3000)
        self.assertGreater(self.reserve()[0], 985)
        self.assertEqual((self.listen(h)[0], h.signals.count((0, 7))), ([], starts))
        t = self.texts()
        self.assertEqual(
            [t[t.index(n) + 1] for n in ('Gaps', 'Longest delay', 'Restarts')], ['0', '0 ms', '0']
        )
        self.finish()

    def test_a_pause_neither_loses_nor_repeats_music(self):
        """What the headphones hold at a pause is gone; the song goes on from what was heard last."""
        self.pauses((0, 400), (0, 5000))

    def test_a_pause_with_a_second_ready_neither_loses_nor_repeats_music(self):
        self.pauses((2, 400), (2, 1500), (2, 5000))

    def pauses(self, *each):
        for self.kept, played in each:
            self.setUp()
            h = self.session(songs=1, seconds=8)
            self.play_pause()
            self.until_heard(h, 12)
            self.wait(played)
            self.play_pause()
            self.until(lambda: h.stream == 'open', 300, 'silence at once')
            self.wait(3000)
            self.play_pause()
            self.until(lambda: len(h.ended) == 2, 12000, 'the end of the song')
            parts = self.music_ms(h)
            self.assertEqual(len(parts), 2)
            self.assertAlmostEqual(sum(parts), 8000, delta=260, msg=f'{parts} after {played} ms')
            self.finish()

    def test_a_skip_is_heard_at_once(self):
        """The second that the headphones still hold of the old song is not played to its end first."""
        self.kept = 2
        h = self.session(songs=3, seconds=8)
        self.play_pause()
        self.wait(4500)
        tapped = self.now
        self.press('/next.bin')
        self.until(lambda: len(h.ended) == 1, 300, 'silence at once')
        self.until_heard(h, 30)
        self.assertEqual(self.file_number(), 2)
        first = next(t for t, _ in h.heard if t > tapped + 100)
        self.assertLess(first - tapped, 700, 'the new song')
        self.assertLess(self.music_ms(h)[0], 4600)
        self.assertTrue(self.says('Tone 2', '0:0'), self.show())
        self.wait(100)
        self.press('/next.bin')
        self.wait(1000)
        self.assertEqual(
            (self.file_number(), len(h.ended)),
            (3, 1),
            'with little in the headphones the new song simply follows'
        )
        self.assertEqual(self.listen(h)[0], [])
        self.finish()

    def test_a_song_in_the_middle_of_the_reserve(self):
        """Another quality is heard a second later and without a break. Ten seconds forward go on from what
        was heard.
        """
        clock = lambda: int(next(x for x in self.texts() if x.startswith('0:'))[2:])
        self.kept = 2
        h = self.session(songs=1, seconds=30)
        self.play_pause()
        self.wait(5000)
        self.go(PLAYER)
        before = clock()
        self.go(SOUND)
        self.press('Quality')
        self.go(PLAYER)
        self.assertIn(clock() - before, (0, 1))
        self.wait(500)
        self.draw()
        self.assertIn(clock() - before, (0, 1, 2))
        self.wait(4500)
        self.assertEqual((len(h.begun), self.listen(h)[0]), (1, []))
        pools = [f[2] for f in frames(h)]
        change = pools.index(31)
        self.assertEqual((set(pools[:change]), set(pools[change:])), ({53}, {31}))
        self.assertGreater(change * 128 / 44.1, 5900, 'the reserve is still in the old quality')
        self.assertAlmostEqual(self.music_ms(h)[0], 10000 - 250, delta=200, msg='nothing is heard twice')
        self.go(TIME)
        self.press('+10')
        self.wait(3000)
        self.go(PLAYER)
        parts = self.music_ms(h)
        self.assertEqual(len(parts), 2)
        self.assertAlmostEqual(clock(), (sum(parts) + 10000) / 1000, delta=1.1)
        self.finish()

    def test_the_last_song_is_heard_to_its_end(self):
        """The headphones are told only then that the music has stopped."""
        self.last_song()

    def test_the_last_song_is_heard_to_its_end_with_a_second_ready(self):
        self.kept = 2
        self.last_song()

    def last_song(self):
        h = self.session(songs=2, seconds=8)
        told, usual = [], h.control_reply

        def reply(d):
            if d[0] & 2 and d[9:10] == b'\x31' and d[13] == 1:
                told.append((self.now, d[14]))
                d[3] == 13 and self.at(5, watch)
            return usual(d)

        def watch():
            self.control(bytes([0x50, 0x11, 0x0E, 3, 0x48, 0, 0, 0x19, 0x58, 0x31, 0, 0, 5, 1, 0, 0, 0, 0]))

        h.control_reply = reply
        watch()
        self.wait(50)
        self.play_pause()
        self.until(lambda: h.ended, 25000, 'the end')
        self.wait(300)
        parts = self.music_ms(h)
        self.assertAlmostEqual(sum(parts), 16000, delta=150)
        self.assertEqual(self.listen(h)[0], [])
        end = h.heard[0][0] + len(h.heard) * 5 * 128 / 44.1
        self.assertGreater(h.ended[0], end - 20, 'paused before the last sound')
        self.assertLess(h.ended[0], end + 700)
        stopped = [t for t, s in told if s == 0][-1]
        self.assertGreater(stopped, end - 20, 'told too early')
        self.finish()

    def test_a_broken_song_at_the_end_cuts_nothing_off(self):
        """The last second of the song before it is still in the headphones then."""
        self.kept = 2
        h = self.session(songs=2, seconds=8)
        self.files[f'{MARKET}/730418301/s002.bin'] = bytes(9000)
        self.play_pause()
        self.until(lambda: h.ended, 15000, 'the end')
        self.assertAlmostEqual(sum(self.music_ms(h)), 8000, delta=100)
        self.wait(1500)
        self.assertEqual(h.stream, 'open')
        self.assertFalse(self.says('Playing'), self.show())
        self.play_pause()
        self.until_heard(h)
        self.finish()

    def test_the_reserve_can_be_chosen(self):
        """It is off as it comes."""
        h = self.session(headphones=Headphones(room=None), songs=1, seconds=30)
        self.play_pause()
        self.wait(4500)
        value = lambda: (self.go(SOUND), self.texts())[1][self.texts().index('Kept ready') + 1]
        line = lambda: (self.go(INFO), self.says('Kept ready'))[1]
        self.assertEqual((value(), line()), ('0 s', False))
        self.assertLess(self.listen(h)[1], 260)
        self.go(SOUND)
        self.assertTrue(self.says('AirPods need 0 s'), self.show())
        for says, ms, byte in (('0.5 s', 500, 16), ('1 s', 1000, 32)):
            self.go(SOUND)
            self.press('Kept ready')
            self.assertEqual(value(), says)
            self.assertEqual(self.files[SETTINGS][5], byte)
            self.assertEqual(len(self.reserve()), 1, 'the least is counted anew')
            self.wait(2500)
            self.assertAlmostEqual(self.reserve()[0], ms, delta=30)
        self.go(SOUND)
        self.press('Kept ready')
        self.assertEqual((value(), line(), self.files[SETTINGS][5]), ('0 s', False, 0))
        self.wait(3500)
        self.assertLess(self.listen(h)[1], 260)
        self.assertEqual((self.listen(h)[0], h.signals.count((0, 7))), ([], 1))
        self.go(SOUND)
        self.press('Kept ready')
        self.press('Joint stereo')
        self.assertEqual(self.files[SETTINGS][5], 17)
        h = self.restart()
        self.assertEqual(value(), '0.5 s')
        self.assertTrue(self.says('On'))
        self.finish()

    def test_a_weak_radio_lowers_the_quality(self):
        h = self.session(seconds=30)
        self.play_pause()
        self.wait(1200)
        self.assertEqual(frames(h)[-1][2], 53)
        quick = self.flow_delay

        def rough(n):
            self.flow_delay = 170 if n % 9 == 0 else quick
            n and self.at(110, lambda: rough(n - 1))

        rough(70)
        self.until(lambda: frames(h) and frames(h)[-1][2] < 53, 9000, 'a lower quality')
        self.wait(1500)
        self.flow_delay = quick
        self.wait(3000)
        self.assertGreaterEqual(frames(h)[-1][2], 31)
        self.assertFalse(h.broke)
        self.finish()

    def test_a_weak_radio_costs_less_quality_with_a_second_ready(self):
        self.kept = 2
        h = self.session(seconds=30)
        self.play_pause()
        self.wait(1200)
        self.assertEqual(frames(h)[-1][2], 53)
        quick = self.flow_delay
        often = [9]

        def rough(n):
            self.flow_delay = 170 if n % often[0] == 0 else quick
            n and self.at(110, lambda: rough(n - 1))

        rough(30)
        self.wait(4000)
        self.assertEqual(
            (frames(h)[-1][2], self.listen(h)[0]), (53, []), 'what the reserve can bridge costs no quality'
        )
        often[0] = 1
        rough(100)
        self.until(lambda: frames(h) and frames(h)[-1][2] < 53, 9000, 'a lower quality')
        self.flow_delay = quick
        often[0] = 1000
        self.wait(3000)
        self.assertGreaterEqual(frames(h)[-1][2], 31)
        self.go(BLUETOOTH)
        self.press('Disconnect')
        self.wait(3000)
        self.play_pause()
        self.until_heard(h, ms=20000)
        self.assertEqual(frames(h)[-1][2], 53)
        self.finish()

    def test_a_pack_disappears_while_it_plays(self):
        self.install(730418299, pack([('Other', 'Someone', tone(900, 8))]))
        h = self.session(seconds=8)
        self.go(LIBRARY)
        self.press('Tone 2')
        self.assertEqual(self.page, PLAYER)
        self.until_heard(h)
        self.hide_app()
        self.remove(730418299)
        self.show_app()
        self.assertTrue(self.says('Tone 2') and self.shows('pause_small.bin'), self.show())
        self.until_heard(h)
        self.hide_app()
        self.remove(730418301)
        self.show_app()
        self.wait(1500)
        self.assertEqual(h.stream, 'open')
        self.assertTrue(self.says('No songs yet'), self.show())
        self.finish()

    def test_a_long_list_in_two_packs(self):
        short = tone(300, 3)
        names = [f'Song {i:02}' for i in range(1, 46)]
        h = self.session(songs=1)
        self.remove(730418301)
        self.hide_app()
        self.install(730418302, pack([(n, 'Second pack', short) for n in names[30:]]))
        self.install(730418301, pack([(n, 'First pack', short) for n in names[:30]]))
        self.show_app()
        seen = []
        for turn in range(6):
            if turn:
                self.press('/right.bin')
            self.assertEqual(self.turns, turn, 'a turned part is shown from its first song on')
            self.assertTrue(self.says(f'{turn + 1}/6', '45 songs'), self.show())
            head = next(i for i in self.items if i[3] == '45 songs')
            self.assertTrue(0 < head[1][1] - self.mark < 20)
            now = [i[3] for i in self.items if i[0] == 'text' and i[1][0] == 24 and i[3].startswith('Song ')]
            self.assertLessEqual(len(now), 8)
            seen += now
        self.assertEqual(seen, names)
        self.assertTrue(self.shows('right_off.bin') and not self.shows('left_off.bin'))
        self.press('/left.bin')
        self.press('Song 33')
        self.assertEqual(self.page, PLAYER)
        self.until_heard(h)
        self.assertTrue(self.says('Song 33', 'Second pack', 'Playing'), self.show())
        self.assertTrue(self.played[-1].endswith('730418302/s003.bin'), self.played[-3:])
        self.press('/previous.bin')
        self.wait(400)
        self.press('/previous.bin')
        self.wait(400)
        self.press('/previous.bin')
        self.until_heard(h)
        self.assertTrue(self.says('Song 30', 'First pack'), self.show())
        self.press('/previous.bin')
        self.wait(300)
        for _ in range(12):
            self.press('/previous.bin')
            self.wait(60)
        self.wait(1000)
        self.assertTrue(self.says('Song 17'), self.show())
        self.press('Library')
        self.assertEqual(self.page, LIBRARY)
        self.assertTrue(self.says('5/6', 'Song 33'), 'the library stays where it was left: ' + self.show())
        self.finish()

    # --- playlists and deleting
    def like(self, title, *lists):
        """Plays a song from the library and puts it into playlists."""
        self.go(LIBRARY)
        self.press(title)
        self.wait(900)
        self.go(SONG)
        self.assertTrue(self.says(title), self.show())
        for l in lists:
            self.press(l)

    def in_lists(self):
        """The playlists that hold the current song."""
        self.go(SONG)
        marks = [i[3].endswith('/on.bin') for i in self.items if i[0] == 'image']
        self.assertEqual(len(marks), 4)
        return [l for l, on in zip(LISTS, marks) if on]

    def open_list(self, name):
        self.go(LIBRARY)
        self.press(name)
        self.assertEqual((self.page, self.title), (LIST, name))

    def tones_shown(self):
        """The songs of the list on this page; the strip on top of the library also has a title."""
        t = [i[3] for i in self.items if i[0] == 'text' and i[1][0] == 24]
        return [x for x in t if x.startswith('Tone')]

    def restart(self, change=lambda files: None):
        """change: what happens to the files meanwhile."""
        self.hide_app()
        kept = dict(self.files)
        change(kept)
        self.setUp()
        self.files = kept
        h = Headphones(paired=True)
        self.found = [(AIRPODS, h)]
        self.start_app()
        return h

    # --- what belongs to the listener outlives every update
    KEPT = (SETTINGS, PEER, VOLUMES)

    def set_everything(self):
        """Quality 39, joint stereo, repeat all, more than half the volume, and the second song for some
        seconds.
        """
        h = self.session(songs=3, seconds=8)
        self.go(SOUND)
        self.press('Quality')
        self.press('Quality')
        self.press('Joint stereo')
        for _ in range(6):
            self.louder()
            self.wait(300)
        self.assertEqual(h.volume, 78)
        self.go(PLAYER)
        self.press_order()
        self.go(LIBRARY)
        self.press('Tone 2')
        self.until_heard(h, 100)
        self.wait(2000)
        self.play_pause()
        self.wait(3000)
        return h

    def still_there(self, h, why='', settings=True, volume=78):
        """Nothing has to be set again, and nobody has to pair: a tap on play is enough. The headphones have
        become loud meanwhile; new ones would get half of it.
        """
        h.volume = 120
        if settings:
            self.go(SOUND)
            self.assertTrue(self.says('Good (39)', 'On'), f'{why}: {self.show()}')
            self.go(PLAYER)
            self.assertEqual(self.order_of(), 'Repeat all', why)
            self.assertTrue(self.says('Tone 2'), f'{why}: {self.show()}')
            self.assertTrue(any(t in ('0:02', '0:03', '0:04') for t in self.texts()), f'{why}: {self.show()}')
        self.go(BLUETOOTH)
        self.assertTrue(self.says('AirPods Pro', 'Reconnect'), f'{why}: {self.show()}')
        self.sent.clear()
        self.go(PLAYER)
        self.play_pause()
        self.until_heard(h, ms=9000)
        self.assertEqual(
            [c for c, _, _ in self.sent if c in (30, 89, 90)], [], f'{why}: searched or paired again'
        )
        self.assertEqual(h.volume, volume, why)
        if settings:
            self.assertEqual((frames(h)[-1][2], h.config[0] & 1), (39, 1), why)

    def test_files_of_the_versions_before(self):
        """Versions before 1.0 left copies of everything in this folder, and the playlists beside it."""
        peer = '424150311122334455660b0018042400416972506f64732050726f' + '00' * 53 + 'ca9c2832'
        volume = '42415632020100001122334455662600' + '00' * 56 + '6874033a'
        lists = bytes.fromhex('42504c31010000000000000000000000014c186dddc5c2976e8de87d')
        song = '373330343138333031000000000000000100014c186dddc5c297'
        self.tones(3, 8)
        self.files.update(
            {
                n: bytes.fromhex(b) for n,
                b in (
                    (SETTINGS, f'425053322721000001000000000000004250533101000100ec0b0000be978860{song}'),
                    (PEER, peer),
                    (VOLUMES, volume)
                )
            }
        )
        self.files[OLD_PLAYLISTS] = lists
        before = {n: self.files[n] for n in self.KEPT}
        h = Headphones(paired=True, room=None)
        h.clock = lambda: self.now
        self.found = [(AIRPODS, h)]
        self.start_app()
        self.assertEqual({n: self.files[n] for n in self.KEPT}, before, 'an update changes nothing in them')
        self.go(SOUND)
        self.assertTrue(self.says('1 s'), self.show())
        self.still_there(h, 'after the update', volume=63)
        self.assertEqual(self.in_lists(), ['Liked'])
        self.assertEqual(self.files[OLD_PLAYLISTS], lists)
        self.press('List 2')
        self.assertIn(PLAYLISTS, self.files)
        self.files[OLD_PLAYLISTS] = b'nobody reads this any more'
        self.restart()
        self.assertEqual(self.in_lists(), ['Liked', 'List 2'])
        self.finish()

    def test_clear_env_takes_nothing_but_the_icons(self):
        """The Canopus app deletes its own folder with everything in it. The icons are written again at the
        next start.
        """
        h = self.set_everything()
        h = self.restart(lambda f: [f.pop(n) for n in list(f) if n.startswith('/data/canopus/')])
        self.still_there(h, 'after Clear Env')
        self.assertEqual(self.asked_band, 0)
        self.assertEqual(self.files[f'{ICONS}/icons.ok'], self.stamp)
        self.finish()

    def test_a_power_cut_while_a_file_gets_its_name(self):
        """The firmware's rename removes the old file first. What was written last counts."""
        self.set_everything()
        h = self.restart(lambda f: [f.update({n[:-4] + '.tmp': f.pop(n)}) for n in self.KEPT])
        self.still_there(h)
        self.assertEqual([n for n in self.files if n.endswith('.tmp')], [])
        self.finish()

    def test_damaged_files_do_no_harm(self):
        """A file that was cut off, that is empty, or that has one wrong bit in it. Then the player begins
        anew, and asks the band for the headphones.
        """
        for what, damage in (
            ('cut off', lambda b: b[:3]),
            ('empty', lambda b: b''),
            ('zeros', lambda b: bytes(len(b))),
            ('a wrong bit', lambda b: b[:2] + bytes([b[2] ^ 1]) + b[3:])
        ):
            with self.subTest(what):
                self.setUp()
                self.set_everything()
                h = self.restart(lambda f: [f.update({n: damage(f[n])}) for n in self.KEPT])
                self.go(SOUND)
                self.assertTrue(self.says('Best (53)', 'Off'), self.show())
                self.wait(1200)
                self.still_there(h, what, settings=False, volume=63)
                self.hide_app()
                self.assertEqual(len(self.files[SETTINGS]), 58)
                self.finish()

    def test_nothing_is_written_if_nothing_is_new(self):
        self.set_everything()
        self.hide_app()
        opened = len(self.opened)
        [(self.show_app(), self.wait(700), self.hide_app()) for _ in range(3)]
        self.assertEqual(
            [n for n in self.opened[opened:] if n.startswith(OWN) and not n.endswith('songs.bin')], []
        )
        self.finish()

    # --- the icons
    def test_the_icons_are_written_once(self):
        names = re.findall(
            r'drawing\("(.+?)", (\d+)',
            (bench.HERE / 'crates/band-player-core/src/icons.rs').read_text(encoding='utf-8')
        )
        sizes = [
            int(x)
            for x in re.findall(
                r'\d+',
                (bench.HERE / 'crates/band-player-core/src/icons.rs').read_text(encoding='utf-8').split(
                    'const SIZES: [u8; 21] = ['
                )[1].split(']')[0]
            )
        ]
        self.assertEqual((len(names), len(sizes)), (27, 21))
        self.files.clear()
        self.start_app()
        icons = {n[len(ICONS) + 1:]: b for n, b in self.files.items() if n.startswith(ICONS + '/')}
        self.assertEqual(set(icons), {'app.bin', 'icons.ok', *(n for n, _ in names)})
        self.assertEqual(icons['icons.ok'], self.stamp)
        for name, size in [('app.bin', 117), *((n, sizes[int(m)]) for n, m in names)]:
            self.assertEqual(
                (len(icons[name]), icons[name][:12]),
                (12 + size * size * 4, struct.pack('<4B4H', 0x19, 0x10, 0, 0, size, size, size * 4, 0)),
                name
            )
        # A next start reads one small file and leaves the rest alone. If that file is missing or from another
        # version, all are written again.
        kept = dict(self.files)
        self.hide_app()
        self.setUp()
        self.files = dict(kept)
        self.start_app()
        self.assertEqual([n for n in self.opened if n.startswith(ICONS)], [f'{ICONS}/icons.ok'])
        self.assertEqual(self.files, kept)
        for change in (
            lambda f: f.pop(f'{ICONS}/icons.ok'),
            lambda f: f.update({f'{ICONS}/icons.ok': b'old!', f'{ICONS}/play.bin': b'of another version'})
        ):
            self.setUp()
            self.files = dict(kept)
            change(self.files)
            self.start_app()
            self.assertEqual(self.files, kept)
        self.finish()

    # --- nothing is left of it
    def delete_all(self):
        self.go(INFO)
        self.press('Delete all')
        self.assertTrue(self.says('Tap again'), self.show())
        self.press('Tap again')

    def test_everything_can_be_deleted(self):
        """Songs, lists, settings, headphones and icons, while music plays. Song packs are watch faces of
        their own.
        """
        files = pack([(f'Direct {i}', 'Plugin', tone(600, 3)) for i in (1, 2, 3)])
        h = self.session(songs=2, seconds=30)
        self.files.update({f'{OWN}/{n}': b for n, b in files.items()})
        self.files[OLD_PLAYLISTS] = b'old'
        self.files['/data/others.bin'] = b'not ours'
        self.hide_app()
        self.show_app()
        self.like('Direct 2', 'Liked', 'List 3')
        self.until_heard(h)
        self.assertEqual(h.stream, 'playing')
        self.assertTrue(h.paired)
        self.go(INFO)
        self.press('Delete all')
        self.wait(4600)
        self.assertTrue(
            self.says('Delete all') and not self.says('Tap again'),
            'the button waited for ever: ' + self.show()
        )
        self.assertEqual(h.stream, 'playing')
        self.delete_all()
        self.assertTrue(self.says('Deleting'), self.show())
        self.until(lambda: self.says('All deleted'), 9000, 'the end')
        self.assertEqual([n for n in self.files if not n.startswith(MARKET)], ['/data/others.bin'])
        self.assertFalse(h.paired)
        self.assertNotEqual(h.stream, 'playing')
        self.assertEqual([v for v in self.fds.values() if v[1] is not None], [])
        # Whatever is tapped now, nothing is written any more, and the phone cannot send anything either.
        for page in PAGES:
            self.go(page)
            self.assertEqual(
                ([i[2] for i in self.items if i[2]], self.says('All deleted')), ([], True), self.show()
            )
        for action in (2, 3, 8, 12, 16, 20, 21, 23, 25, 28):
            self.tap(action << 24)
            self.wait(100)
        begin = struct.pack('<4B4I', 0x10, 9, 0, 0, 1, 0, 9000, 1)
        self.assertNotEqual(self.ask_player(begin)[2], 0)
        self.hide_app()
        self.wait(3000)
        self.show_app()
        self.wait(1000)
        self.assertEqual([n for n in self.files if not n.startswith(MARKET)], ['/data/others.bin'])
        self.finish()
        # After a restart it is like new.
        h = self.restart()
        h.paired = False
        self.assertEqual(self.files[f'{ICONS}/icons.ok'], self.stamp)
        self.assertTrue(self.says('Tone 1') and not self.says('Direct'), self.show())
        self.go(SOUND)
        self.assertTrue(self.says('Best (53)'), self.show())
        self.assertEqual(self.in_lists(), [])
        self.finish()

    def test_everything_can_be_deleted_without_headphones(self):
        """Nobody was ever connected, or they are away. A file that cannot be deleted is told, and the player
        goes on.
        """
        self.tones()
        self.files[f'{OWN}/songs.bin'] = pack([('Direct', 'Plugin', tone(600, 3))])['songs.bin']
        self.start_app()
        self.delete_all()
        self.until(lambda: self.says('All deleted'), 9000, 'the end')
        self.assertEqual([n for n in self.files if not n.startswith(MARKET)], [])
        self.finish()
        self.setUp()
        h = self.session(songs=1)
        self.go(BLUETOOTH)
        self.press('Disconnect')
        self.wait(2000)
        self.delete_all()
        self.until(lambda: self.says('All deleted'), 9000, 'the end')
        self.assertFalse(h.paired)
        self.finish()
        self.setUp()
        h = self.session(songs=1)
        self.stuck = PEER
        self.hide_app()
        self.show_app()
        self.delete_all()
        self.until(lambda: self.says('Delete all'), 9000, 'the way back')
        self.assertIn(PEER, self.files)
        self.finish()

    def test_the_band_knows_the_headphones(self):
        """Without a file of ours: headphones that somebody else has paired, like another player. The newest
        ones count, and phones are none. As the emulated band showed, it often does not know any more what
        the headphones are; the same may be true for the iPhone that it belongs to.
        """
        A = bytes.fromhex('0A0B0C0D0E0F')
        phone, own, old, nameless = (A, 0x7A020C, 'Jemands iPhone'.encode()), (A, 0, b'iPhone'), (
            bytes.fromhex('AABBCCDDEEFF'), 0x240404, b'Old ones'
        ), (bytes.fromhex('AABBCCDDEE00'), 0, b'')
        gone = lambda f: [f.pop(n) for n in self.KEPT]
        bound = lambda others: own in others and self.uc.mem_write(0x2009CD42, A)
        for others, kind in (
            ((), 0x240418), ((phone,), 0x240418), ((old, phone), 0x240418), ((), 0), ((old, phone), 0),
            ((own,), 0), ((nameless, old, own), 0)
        ):
            with self.subTest(others=[n for _, _, n in others], kind=kind):
                self.setUp()
                self.set_everything()
                self.hide_app()
                files = dict(self.files)
                gone(files)
                self.setUp()
                self.files = files
                self.also_paired, self.kind = others, kind
                bound(others)
                h = Headphones(paired=True)
                h.clock = lambda: self.now
                self.found = [(AIRPODS, h)]
                self.start_app()
                self.assertTrue(self.says('Tone 1'), self.show())
                self.still_there(h, settings=False, volume=63)
                self.wait(2000)
                self.assertEqual(self.asked_band, 1, 'once is enough')
                self.assertEqual(
                    self.files[PEER],
                    bytes.fromhex(
                        '424150311122334455660b0018042400416972506f64732050726f' + '00' * 53 + 'ca9c2832'
                    ) if kind else self.files[PEER],
                    'remembered from now on'
                )
                self.assertIn(b'AirPods Pro', self.files[PEER])
                self.finish()
        for others in ((), (phone,), (own,), (phone, nameless)):
            with self.subTest(nobody=[n for _, _, n in others]):
                self.setUp()
                self.tones()
                self.also_paired = others
                bound(others)
                self.start_app()
                self.wait(2000)
                self.assertEqual((self.asked_band, self.says('Reconnect')), (1, False))
                self.go(BLUETOOTH)
                self.assertTrue(self.says('Search'), self.show())
                self.assertNotIn(PEER, self.files)
                self.finish()

    def test_the_band_is_asked_once_bluetooth_is_on(self):
        """It is off when the player opens, or the service cannot be asked yet."""
        self.tones()
        h = Headphones(paired=True)
        h.clock = lambda: self.now
        self.found = [(AIRPODS, h)]
        self.power = 0
        self.start_app()
        self.wait(2000)
        self.assertEqual(self.asked_band, 0)
        self.power = 4
        self.tell(0, 4)
        self.wait(1500)
        self.assertEqual(self.asked_band, 1)
        self.still_there(h, settings=False, volume=63)
        self.finish()
        self.setUp()
        self.tones()
        h = Headphones(paired=True)
        h.clock = lambda: self.now
        self.found = [(AIRPODS, h)]
        real, busy = self.send, [3]

        def send():  # the first three questions do not get through
            if self.rd(self.r(1), 2) == b'\x2d\0' and busy[0]:
                busy[0] -= 1
                return 0
            return real()

        self.send = send
        self.start_app()
        self.wait(2500)
        self.assertEqual((busy, self.asked_band), ([0], 1))
        self.still_there(h, settings=False, volume=63)
        self.finish()

    def test_the_library_leads_everywhere(self):
        h = self.session(songs=3)
        self.go(LIBRARY)
        self.assertTrue(
            self.says(
                'BandTune', '3 songs', 'In order', *LISTS, 'AirPods Pro', 'Connected', 'Version ' + VERSION
            ),
            self.show()
        )
        self.tap(next(i[2] for i in self.items if i[2] == 1 << 24 | PLAYER))
        self.assertEqual(self.page, PLAYER, 'the strip on top leads to the song, without starting it')
        self.assertTrue(self.says('Player', 'Tone 1', 'Artist 1'), self.show())
        for label, page, words in (
            ('Liked', LIST, ('Liked', '0 songs')),
            ('List 2', LIST, ('List 2', '0 songs')),
            ('AirPods Pro', BLUETOOTH, ('Connected',)),
            ('Info', INFO, (VERSION, 'github.com/'))
        ):
            self.go(LIBRARY)
            self.press(label)
            self.assertEqual(self.page, page, label)
            self.assertTrue(self.says(*words), self.show())
        self.go(PLAYER)
        cover = next(i for i in self.items if i[0] == 'image' and i[1][2:] == (130, 130))
        self.tap(cover[2])
        self.assertEqual(self.page, SONG)
        self.assertTrue(
            self.says('Tone 1', 'Delete song', *LISTS), 'the cover leads to the current song: ' + self.show()
        )
        self.go(PLAYER)
        self.press('0:00')
        self.assertEqual(self.page, TIME)
        self.assertTrue(self.says('Sleep timer', 'Stop'))
        self.go(PLAYER)
        self.press('/headphones.bin')
        self.assertEqual(self.page, SOUND)
        self.assertTrue(
            self.says('Volume', 'AirPods Pro', 'Quality', 'Best (53)', 'Joint stereo', 'Kept ready', '0 s'),
            self.show()
        )
        self.go(PLAYER)
        self.press('Library')
        self.assertEqual(self.page, LIBRARY)
        self.go(INFO)
        size = sum(len(b) for n, b in self.files.items() if '/s0' in n)
        t = self.texts()
        self.assertEqual(t[t.index('Songs') + 1], f'{size / 1e6:.1f} MB')
        self.assertAlmostEqual(
            float(t[t.index('Free storage') + 1].split()[0]),
            (self.disk - sum(map(len, self.files.values()))) / 1e6,
            delta=1
        )
        self.finish()

    def test_what_plays_can_be_seen_and_found(self):
        """The playlist that plays and its song have a blue rim, and the player's button names the list."""
        h = self.session(songs=4, seconds=60)
        self.like('Tone 2', 'Liked', 'List 2')
        self.like('Tone 3', 'Liked')
        # All songs play: the button is the library's, and there only the song has a rim.
        self.go(PLAYER)
        self.press('Library')
        self.assertEqual((self.page, self.rimmed()), (LIBRARY, ['Tone 3']))
        # A look into a playlist changes nothing. The song has its rim there too.
        self.press('Liked')
        self.assertEqual((self.page, self.rimmed()), (LIST, ['Tone 3']))
        self.go(PLAYER)
        self.assertTrue(self.says('Library'), self.show())
        # Now the playlist plays.
        self.go(LIST)
        self.press('Tone 2')
        self.assertEqual(self.page, PLAYER)
        self.wait(900)
        self.go(PLAYER)
        self.assertFalse(self.says('Library'), self.show())
        self.assertEqual(self.rims, [])
        self.press('Liked')
        self.assertEqual((self.page, self.title, self.rimmed()), (LIST, 'Liked', ['Tone 2']))
        self.go(LIBRARY)
        self.assertEqual(self.rimmed(), ['Liked', 'Tone 2'])
        # Another list that holds the song shows it, but the button still leads to the one that plays.
        self.press('List 2')
        self.assertEqual((self.title, self.rimmed()), ('List 2', ['Tone 2']))
        self.go(PLAYER)
        self.press('Liked')
        self.assertEqual((self.page, self.title), (LIST, 'Liked'))
        # The rim goes on with the music, and stays while it is paused.
        self.go(PLAYER)
        self.press('/next.bin')
        self.wait(900)
        self.go(LIBRARY)
        self.assertEqual(self.rimmed(), ['Liked', 'Tone 3'])
        self.play_pause()
        self.wait(300)
        self.go(LIBRARY)
        self.assertEqual(self.rimmed(), ['Liked', 'Tone 3'])
        # A song from the library: no playlist has a rim any more.
        self.press('Tone 4')
        self.wait(900)
        self.go(LIBRARY)
        self.assertEqual(self.rimmed(), ['Tone 4'])
        self.go(PLAYER)
        self.press('Library')
        self.assertEqual(self.page, LIBRARY)
        self.finish()

    def test_the_strip_on_top_of_the_library(self):
        h = self.session(songs=3, seconds=8)
        self.go(LIBRARY)
        self.press('/play_small.bin')
        self.assertEqual(self.page, LIBRARY)
        self.until_heard(h)
        self.draw()
        self.assertTrue(self.shows('pause_small.bin'), self.show())
        self.press('/pause_small.bin')
        self.until(lambda: h.stream == 'open', 300, 'silence')
        self.assertTrue(self.shows('play_small.bin'))
        self.press('/play_small.bin')
        self.until_heard(h)
        for c in sorted((c for c, v in self.channels.items() if v[3]), reverse=True):
            self.closed(c, 8)
        self.wait(1500)
        self.assertTrue(self.says('No device', 'Not connected'), self.show())
        self.finish()

    def test_songs_go_into_playlists_and_out(self):
        h = self.session(songs=4)
        self.like('Tone 3', 'Liked', 'List 2')
        self.assertEqual(self.in_lists(), ['Liked', 'List 2'])
        self.like('Tone 1', 'Liked')
        self.open_list('Liked')
        self.assertEqual(self.tones_shown(), ['Tone 3', 'Tone 1'])
        self.open_list('List 1')
        self.assertTrue(self.says('0 songs', 'Tap the cover'), self.show())
        self.assertEqual(self.in_lists(), ['Liked'])
        self.press('Liked')
        self.assertEqual(self.in_lists(), [])
        h = self.restart()
        self.open_list('Liked')
        self.assertEqual(self.tones_shown(), ['Tone 3'])
        self.open_list('List 2')
        self.assertEqual(self.tones_shown(), ['Tone 3'])
        self.finish()

    def test_the_heart_likes_the_song_that_is_shown(self):
        """If the next song began just now, the finger was meant for the one before it, and nothing happens.
        """
        h = self.session(songs=2, seconds=8)
        self.go(PLAYER)
        self.press('/heart_off.bin')
        self.assertTrue(self.shows('heart.bin'))
        self.assertEqual(self.in_lists(), ['Liked'])
        self.go(PLAYER)
        self.press('/heart.bin')
        self.assertTrue(self.shows('heart_off.bin'))
        self.assertEqual(self.in_lists(), [])
        self.play_pause()
        self.until_heard(h)
        self.until(lambda: (self.draw(), self.says('Tone 2'))[1], 12000, 'the next song')
        self.press('/heart_off.bin')
        self.assertTrue(self.shows('heart_off.bin'), 'the new song was taken for the old one')
        self.wait(800)
        self.press('/heart_off.bin')
        self.assertTrue(self.shows('heart.bin'))
        self.open_list('Liked')
        self.assertEqual(self.tones_shown(), ['Tone 2'])
        self.finish()

    def test_a_new_order_says_its_name_for_a_moment(self):
        h = self.session(songs=2)
        self.go(PLAYER)
        for name in ('Repeat all', 'Repeat one', 'Shuffle', 'In order'):
            self.press_order()
            self.assertEqual(self.order_of(), name)
            self.assertTrue(self.says(name) and not self.says('Artist'), self.show())
            self.wait(2600)
            self.assertTrue(self.says('Artist 1') and not self.says(name), self.show())
        self.finish()

    def test_a_playlist_plays_through_in_its_own_order(self):
        h = self.session(songs=4)
        self.like('Tone 3', 'List 1')
        self.like('Tone 1', 'List 1')
        self.open_list('List 1')
        self.assertEqual(self.order_of(), 'In order')
        self.played.clear()
        self.press('Tone 3')
        self.assertEqual(self.page, PLAYER)
        self.until(lambda: h.stream == 'open' and len(h.heard) > 300, 25000, 'the end of the playlist')
        self.assertEqual(self.names(), [3, 1])
        self.assertLess(self.longest_pause(h, 200), 4000)
        self.open_list('List 1')
        self.press_order()
        self.assertEqual(self.order_of(), 'Repeat all')
        self.assertTrue(self.says('Repeat all'))
        self.played.clear()
        self.press('Tone 1')
        self.until(lambda: len(self.names()) >= 3, 20000, 'the round again')
        self.assertEqual(self.names()[:3], [1, 3, 1])
        self.go(LIBRARY)
        self.assertEqual(self.order_of(), 'In order', 'the library got the order of the playlist')
        self.go(PLAYER)
        self.assertEqual(self.order_of(), 'Repeat all')
        self.press_order()
        self.open_list('List 1')
        self.assertEqual(self.order_of(), 'Repeat one')
        self.go(LIBRARY)
        self.press('Tone 2')
        self.assertEqual(self.order_of(), 'In order')
        self.press_order(3)
        h = self.restart()
        self.assertEqual(self.order_of(), 'Shuffle')
        self.open_list('List 1')
        self.assertEqual(self.order_of(), 'Repeat one')
        self.open_list('List 3')
        self.assertEqual(self.order_of(), 'In order')
        self.finish()

    def test_library_and_playlist_keep_their_places(self):
        """Each has its own part on the page, and a tap plays what stands there."""
        h = self.session(songs=1)
        short = tone(300, 3)
        self.install(730418302, pack([(f'Song {i:02}', 'Many', short) for i in range(1, 31)]))
        self.hide_app()
        self.show_app()
        self.press('/right.bin')
        self.assertTrue(self.says('2/4', 'Song 08', 'Song 15'), self.show())
        self.press('Song 10')
        self.wait(900)
        self.go(SONG)
        self.press('List 1')
        self.open_list('List 1')
        self.assertTrue(self.says('1 song', 'Song 10'))
        self.go(LIBRARY)
        self.assertTrue(self.says('2/4', 'Song 08'), self.show())
        self.press('/right.bin')
        self.open_list('List 1')
        self.assertFalse(self.says('2/4'))
        self.press('Song 10')
        self.wait(500)
        self.assertTrue(self.says('Song 10'))
        self.go(LIBRARY)
        self.press('Song 20')
        self.wait(500)
        self.assertTrue(self.says('Song 20'))
        self.finish()

    def test_after_a_restart_the_playlist_goes_on(self):
        h = self.session(songs=4, seconds=8)
        self.like('Tone 4', 'Liked')
        self.like('Tone 2', 'Liked')
        self.open_list('Liked')
        self.press('Tone 4')
        self.wait(3000)
        self.play_pause()
        h = self.restart()
        self.go(PLAYER)
        self.assertTrue(self.says('Tone 4', '0:02'), self.show())
        self.played.clear()
        self.play_pause()
        self.until_heard(h, ms=9000)
        self.press('/next.bin')
        self.until_heard(h)
        self.assertTrue(self.says('Tone 2'), self.show())
        self.finish()

    def test_songs_leave_the_playlist_that_plays(self):
        """Reported from the real band: three songs are on repeat, two of them are taken out, and still all
        three went round until somebody tapped a song of the playlist.
        """
        h = self.session(songs=4, seconds=8)
        for n in (1, 2, 3):
            self.like(f'Tone {n}', 'Liked')
        self.open_list('Liked')
        self.press_order()
        self.assertEqual(self.order_of(), 'Repeat all')
        self.press('Tone 1')
        self.until_heard(h)
        for n in (1, 2):
            self.wait(900)
            self.go(SONG)
            self.assertTrue(self.says(f'Tone {n}'), self.show())
            self.press('Liked')
            self.until_heard(h, ms=1500)
            self.assertTrue(self.says(f'Tone {n + 1}'), self.show())
            self.go(PLAYER)
            self.assertTrue(self.says(f'Tone {n + 1}', 'Playing', 'Liked'), self.show())
        self.played.clear()
        self.until(lambda: len(self.names()) >= 2, 20000, 'the last song once more')
        self.assertEqual(self.names(), [3, 3])
        self.open_list('Liked')
        self.assertEqual(self.tones_shown(), ['Tone 3'])
        # Without any song left the music ends. This one is on the band all the same.
        self.go(PLAYER)
        self.press('/heart.bin')
        self.wait(1000)
        self.assertTrue(self.says('Tone 3', 'Library') and not self.says('Playing'), self.show())
        self.assertEqual(h.stream, 'open')
        self.play_pause()
        self.until_heard(h)
        self.press('/next.bin')
        self.until_heard(h)
        self.assertTrue(self.says('Tone 4', 'Playing'), self.show())
        self.finish()

    def test_a_song_goes_out_of_a_playlist_that_does_not_play(self):
        h = self.session(songs=3, seconds=8)
        self.like('Tone 1', 'Liked', 'List 1')
        self.like('Tone 2', 'Liked')
        self.open_list('Liked')
        self.press('Tone 1')
        self.until_heard(h)
        since = len(h.heard)
        self.wait(900)
        self.go(SONG)
        self.press('List 1')
        self.wait(1500)
        self.assertEqual(self.in_lists(), ['Liked'])
        self.go(PLAYER)
        self.assertTrue(self.says('Tone 1', 'Playing', 'Liked'), self.show())
        self.assertLess(self.longest_pause(h, since - 1), 60)
        self.finish()

    def test_deleting_the_song_that_plays(self):
        h = self.session(songs=3, seconds=8)
        self.like('Tone 2', 'Liked', 'List 3')
        self.go(PLAYER)
        self.until_heard(h)
        self.go(SONG)
        free = self.disk - sum(map(len, self.files.values()))
        size = len(self.files[f'{MARKET}/730418301/s002.bin'])
        self.press('Delete song')
        self.assertTrue(self.says('Tap again'), self.show())
        self.assertIn(f'{MARKET}/730418301/s002.bin', self.files)
        self.press('Tap again')
        self.wait(1500)
        self.assertNotIn(f'{MARKET}/730418301/s002.bin', self.files)
        self.go(PLAYER)
        self.assertTrue(self.says('Tone 3', 'Playing'), self.show())
        self.until_heard(h)
        self.go(LIBRARY)
        self.assertEqual(self.tones_shown(), ['Tone 1', 'Tone 3'])
        self.open_list('Liked')
        self.assertTrue(self.says('0 songs', 'Tap the heart'), self.show())
        self.assertFalse(
            [v for v in self.fds.values() if v[0].endswith('s002.bin') and v[1] is not None],
            'its file was still open'
        )
        self.assertGreater(self.disk - sum(map(len, self.files.values())), free + size - 5000)
        h = self.restart()
        self.assertEqual(self.tones_shown(), ['Tone 1', 'Tone 3'])
        self.finish()

    def test_deleting_songs_until_none_is_left(self):
        h = self.session(songs=3)
        self.go(LIBRARY)
        self.press('Tone 3')
        self.wait(500)
        self.play_pause()
        self.wait(500)
        for left in (2, 1, 0):
            self.go(SONG)
            self.press('Delete song')
            self.press('Tap again')
            self.wait(1200)
            self.go(LIBRARY)
            self.assertTrue(self.says(f'{left} song' if left else 'No songs yet'), self.show())
            self.go(PLAYER)
            self.assertFalse(self.says('Playing'), 'it was paused: ' + self.show())
        self.go(SONG)
        self.assertTrue(self.says('No song chosen'), self.show())
        self.assertFalse([n for n in self.files if '/s0' in n])
        self.finish()

    def test_deleting_the_only_song_of_a_playlist_ends_the_music(self):
        h = self.session(songs=3, seconds=8)
        self.like('Tone 2', 'List 1')
        self.open_list('List 1')
        self.press('Tone 2')
        self.until_heard(h)
        self.go(SONG)
        self.press('Delete song')
        self.press('Tap again')
        self.wait(2000)
        self.go(PLAYER)
        self.assertFalse(self.says('Playing'), self.show())
        self.assertEqual(h.stream, 'open')
        self.assertTrue(self.says('Tone 1'), self.show())
        self.play_pause()
        self.until_heard(h)
        self.finish()

    def test_the_second_tap_never_hits_another_song(self):
        h = self.session(songs=3)
        self.play_pause()
        self.until_heard(h, 150)
        self.go(SONG)
        self.press('Delete song')
        self.until(lambda: self.file_number() == 2, 5000, 'the next song')
        self.draw()
        self.assertTrue(self.says('Tone 1'), 'the end of the first song can still be heard')
        self.until(lambda: self.says('Tone 2'), 1800, 'the next song on the page')
        self.assertTrue(self.says('Delete song'), self.show())
        self.press('Delete song')
        self.wait(500)
        self.assertEqual(len([n for n in self.files if '/s0' in n]), 3)
        self.wait(5000)
        self.draw()
        self.assertTrue(self.says('Delete song'), 'it went on waiting for the second tap')
        self.finish()

    def test_songs_that_came_without_a_watch_face(self):
        """The plugin for AstroBox puts them into the player's own folder; a deleted one there leaves a free
        place.
        """
        files = pack([(f'Direct {i}', 'Plugin', tone(600 + 100 * (i > 1), 3)) for i in (1, 2, 3)])
        index = files['songs.bin']
        files['songs.bin'] = index[:64 + 512] + bytes(4) + index[64 + 516:]
        h = self.session(songs=1)
        self.hide_app()
        self.files.update({f'{OWN}/{n}': b for n, b in files.items()})
        self.show_app()
        self.go(LIBRARY)
        self.assertEqual(
            [
                i[3]
                for i in self.items
                if i[0] == 'text' and i[1][0] == 24 and i[3].startswith(('Tone', 'Direct'))
            ],
            ['Tone 1', 'Direct 1', 'Direct 3']
        )
        self.press('Direct 3')
        self.until_heard(h)
        self.assertTrue(self.played[-1].endswith(OWN + '/s003.bin'), self.played[-2:])
        self.go(SONG)
        self.press('Delete song')
        self.press('Tap again')
        self.wait(1200)
        self.assertNotIn(OWN + '/s003.bin', self.files)
        self.assertEqual(self.files[OWN + '/songs.bin'][64 + 1024:64 + 1028], bytes(4))
        self.finish()

    def test_a_song_comes_from_the_phone_while_the_page_is_open(self):
        h = self.session(songs=2)
        self.play_pause()
        self.until_heard(h)
        self.go(LIBRARY)
        files = pack([('Sent', 'Phone', tone(700, 8))])
        self.files.update({f'{OWN}/{n}': b for n, b in files.items()})
        self.wait(600)
        self.assertFalse(self.says('Sent'), 'nobody has said so yet')
        arrived = next(v for k, v in self.symbols.items() if '6upload7ARRIVED' in k)
        n = len(h.heard)
        self.w(arrived, self.w(arrived) + 1)
        self.wait(1200)
        self.assertTrue(self.says('3 songs', 'Sent', 'Tone 1', 'Tone 2'), self.show())
        self.assertGreater(len(h.heard) - n, 60, 'the music went on')
        self.press('Sent')
        self.wait(2500)
        self.assertTrue(self.says('Sent', 'Playing'), self.show())
        self.finish()

    def test_a_damaged_playlist_file(self):
        h = self.session(songs=2)
        self.like('Tone 2', 'Liked')
        self.files[PLAYLISTS] = self.files[PLAYLISTS][:-3]
        h = self.restart()
        self.open_list('Liked')
        self.assertTrue(self.says('0 songs'), self.show())
        self.go(LIBRARY)
        self.assertTrue(self.says('Tone 1', 'Tone 2'))
        self.finish()

    def restless(self, seed, steps=70):
        """Somebody taps everything in any order, presses the headphones, walks away and comes back. Then it
        must still play. Even numbers have AirPods, which break down if the reserve is switched on, so
        nobody does that there.
        """
        r = random.Random(seed)
        h = self.session(songs=4, headphones=Headphones(room=300 if seed % 2 == 0 else None))
        did = []

        def leave():
            for c in sorted((c for c, v in self.channels.items() if v[3]), reverse=True):
                self.closed(c, 8)

        try:
            for _ in range(steps):
                what = r.choices(('tap', 'page', 'button', 'leave', 'hide', 'deaf'), (60, 14, 14, 4, 6, 2))[0]
                if what == 'tap' and self.shown:
                    actions = sorted(
                        {
                            i[2]
                            for i in self.items
                            if i[2] and i[2] >> 24 != FORGET and not (h.room and i[2] >> 24 == RESERVE)
                        }
                    )
                    if actions:
                        did.append((self.page, r.choice(actions)))
                        self.tap(did[-1][1])
                elif what == 'page' and self.shown:
                    did.append(('page', r.randrange(8)))
                    self.go(did[-1][1])
                elif what == 'button' and any(v[0] == 0x17 and v[3] for v in self.channels.values()):
                    did.append(('button', r.choice((0x44, 0x46, 0x4B, 0x4C))))
                    self.button(did[-1][1])
                elif what == 'leave':
                    did.append(('leave', self.now))
                    leave()
                elif what == 'hide':
                    did.append(('hide' if self.shown else 'show', 0))
                    self.hide_app() if self.shown else self.show_app()
                elif what == 'deaf':
                    did.append(('deaf', h.answer))
                    h.answer = not h.answer
                self.wait(r.choice((0, 0, 5, 30, 120, 400, 1500)))
            did.append(('now calm', self.now))
            h.answer = True
            self.shown or self.show_app()
            self.wait(9000)
            self.go(BLUETOOTH)
            for _ in range(3):
                if self.says('Connected'):
                    break
                if self.says('Stop search'):
                    self.press('Stop search')
                    self.wait(1500)
                self.press('Reconnect' if self.says('Reconnect') else 'Search')
                self.wait(1500)
                if self.says('Signal') and not self.says('Connect'):
                    self.press('AirPods Pro')
                try:
                    self.until(
                        lambda: self.says('Connected') or self.says("Can't connect"), 20000, 'an answer'
                    )
                except AssertionError:
                    pass
            self.assertTrue(self.says('Connected'), self.show())  # it may have deleted some
            self.go(LIBRARY)
            there = self.tones_shown()
            song = 'Tone 2' if 'Tone 2' in there else there[0]
            self.press(song)
            self.until_heard(h, 100)
            self.assertTrue(self.says(song, 'Playing'), self.show())
            self.finish()
        except BaseException:
            print('seed', seed, 'did', did, '| state', self.show(), file=sys.stderr)
            raise

    def test_play_right_after_a_restart(self):
        """Bluetooth is not ready yet when the tap comes."""
        h = self.session()
        kept = dict(self.files)
        self.setUp()
        self.files = kept
        h = Headphones(paired=True)
        self.found = [(AIRPODS, h)]
        self.start_app()
        self.play_pause()
        self.assertTrue(self.says('Connecting'), self.show())
        self.until_heard(h, ms=6000)
        self.finish()

    def test_settings_survive_a_restart(self):
        h = self.session(seconds=8)
        self.press_order()
        self.go(LIBRARY)
        self.press('Tone 3')
        self.wait(3000)
        self.play_pause()
        self.hide_app()
        kept = {n: b for n, b in self.files.items()}
        self.setUp()
        self.files = kept
        h = Headphones(paired=True)
        self.found = [(AIRPODS, h)]
        self.start_app()
        self.go(PLAYER)
        self.assertTrue(self.says('Tone 3', '0:02'), self.show())
        self.assertEqual(self.order_of(), 'Repeat all')
        self.play_pause()
        self.until_heard(h, ms=20000)
        self.assertEqual(self.file_number(), 3)
        self.finish()

    def test_memory_stays_level(self):
        h = self.session(songs=2, seconds=8)
        self.play_pause()
        self.until_heard(h, 10)
        level = None
        for n in range(24):
            self.press('/next.bin')
            self.wait(150)
            if n % 6 == 5:
                self.play_pause()
                self.wait(4000)
                now = sorted(self.blocks.values())
                self.assertEqual(now, level or now, 'memory left behind')
                level = now
                self.play_pause()
                self.wait(500)
        self.finish()

    def test_another_player_that_runs_is_respected(self):
        self.tones()
        self.w(0x200D6200, CB | 1)
        self.start_app()
        self.assertTrue(self.says('Restart') or self.says('restart'), self.show())
        self.assertEqual(self.w(0x200D6200), CB | 1)
        for page in PAGES:
            for action in {i[2] for i in (self.go(page), self.items)[1] if i[2] and i[2] >> 24 != FORGET}:
                self.page = page
                self.tap(action)
                self.wait(100)
        self.wait(1000)
        self.assertEqual(self.sent, [])
        self.assertEqual(self.w(0x200D6200), CB | 1)
        self.finish()


for _seed in range(1, int(os.environ.get('RESTLESS', 6)) + 1):
    setattr(Player, f'test_a_restless_listener_{_seed}', lambda self, seed=_seed: self.restless(seed))


def load_tests(loader, tests, pattern):
    return unittest.TestSuite(Player(n) for n in sorted(vars(Player)) if n.startswith('test_'))


if __name__ == '__main__':
    if len(sys.argv) > 1:
        unittest.main()
    from concurrent.futures import ThreadPoolExecutor
    for hertz in (300, 400, 500, 600, 700, 900):
        for seconds in (3, 8, 30):
            tone(hertz, seconds)
    names = [n for n in sorted(vars(Player)) if n.startswith('test_')]

    def run(n):
        t = time.monotonic()
        r = subprocess.run([sys.executable, __file__, 'Player.' + n], capture_output=True, text=True)
        return n, r, time.monotonic() - t

    with ThreadPoolExecutor(
        int(os.environ.get('BENCH_JOBS') or max(2, (os.cpu_count() or 2) * 9 // 16))
    ) as pool:
        results = list(pool.map(run, names))
    for n, r, t in results:
        print(f'{"ok  " if r.returncode == 0 else "FAIL"} {n[5:].replace("_", " ")} ({t:.0f} s)')
        r.returncode and print(r.stderr)
    sys.exit(any(r.returncode for _, r, _ in results))
