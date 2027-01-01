#!/usr/bin/env python3
"""Run the packaged Band 10 module against the band's own firmware, with simulated headphones.

The module is taken from the .canopus package, linked at a fixed address and
executed in Unicorn together with the exact 3.1.33 image. The firmware's own
code handles registration, timers, service records, buffers and the request
packets. Modelled here: the heap, the clock, files, the page service, the
Bluetooth service on the other end of the socket, and the headphones.

It does not show how the radio, the scheduler or a real band behave.

needs CANOPUS_O66_3133, the path of vela_ap.bin
"""
import heapq, io, os, re, struct, subprocess, sys, tarfile, time, unittest
from pathlib import Path

HERE = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))
import band10_firmware_calls as base
from band10_firmware_calls import *
from unicorn import UC_PROT_READ, UC_PROT_EXEC

VERSION = re.search(r'^version = "(.+?)"', (HERE / 'Canopus.toml').read_text(encoding='utf-8'), re.M).group(1)
PACKAGE = Path(os.environ.get('BAND10_PACKAGE', HERE / f'dist/bandtune-{VERSION}.canopus'))
OUT = Path(os.environ.get('BAND10_MODULE_OUT', HERE / 'build/band10-module-bench'))
ENQUEUE, EXTERNAL, EXPIRE, REGISTER = 0x0C3B32A0, 0x0C3B3DA0, 0x0C3B3234, 0x0C4C8852
WORK_QUEUE, TIMER_ADD, SET_PARAM, THIS_TASK = 0x0C0EA02C, 0x0C4E5650, 0x0C0E86CC, 0x20093A80
CONNECT, SEND_PACKET, DISCONNECT = 0x0C3C3B69, 0x0C3C41A9, 0x0C3C6CE1
STUBS, CTX, PAGE, TREE = 0x1C2E0000, 0x200DC000, 0x200DC800, 0x200DC900
AIRPODS = bytes.fromhex('112233445566')
UI = (
    'capabilities tree_begin tree_commit tree_abort end navigation_page section text status_row '
    'button action_row switch_row navigation_header component node_set_style node_set_layout '
    'set_entry close_page route node_set_visual control post'
).split()
TIME = (
    'monotonic_ms realtime_ms sleep_ms timer_create timer_start timer_stop timer_destroy '
    'timer_set_background'
).split()
MEM = 'alloc calloc realloc free available used'.split()
PHONE = 'send listen remote_listening'.split()
# The tasks with their priorities: the Bluetooth task, the page's, the worker above all, and the band's
# program for the phone ("miwear_bluetooth"), in which the news of the Bluetooth service come in.
OWNER_TASK, PAGE_TASK, WORKER_TASK, NEWS_TASK = TASKS = 0x200DA000, 0x200DA200, 0x200DA400, 0x200DA600


def package():
    with tarfile.open(PACKAGE) as t:
        files = {m.name: t.extractfile(m).read() for m in t.getmembers() if m.isfile()}
    return next(v for k, v in files.items() if k.endswith('.elf'))


def link(elf):
    OUT.mkdir(parents=True, exist_ok=True)
    tag = str(os.getpid())
    obj, script, out = (OUT / f'{tag}.{x}' for x in ('o', 'ld', 'elf'))
    obj.write_bytes(elf)
    script.write_text(
        'SECTIONS { . = %#x; .text : { *(.text*) } .rodata : { *(.rodata*) } .data : { *(.data*) } .init_array : { *(.init_array*) } .fini_array : { *(.fini_array*) } .bss : { *(.bss*) *(COMMON) } }\n'
        % CODE
    )
    subprocess.run(
        ['ld.lld', '-T', str(script), '-e', '0', '-o', str(out), str(obj)], check=True, capture_output=True
    )
    d = out.read_bytes()
    for p in (obj, script, out):
        p.unlink()
    shoff, = struct.unpack_from('<I', d, 32)
    size, count = struct.unpack_from('<HH', d, 46)
    sections = [struct.unpack_from('<10I', d, shoff + n * size) for n in range(count)]
    loads, symbols = [], {}
    for s in sections:
        _, kind, flags, addr, at, length, link_, _, _, stride = s
        if flags & 2 and length:
            loads.append((addr, bytes(length) if kind == 8 else d[at:at + length], flags))
        if kind == 2:
            text = d[sections[link_][4]:sections[link_][4] + sections[link_][5]]
            for i in range(at, at + length, stride):
                name, value = struct.unpack_from('<II', d, i)
                symbols[text[name:text.index(b'\0', name)].decode()] = value
    return loads, symbols


class Headphones:
    """The far end: answers AVDTP like a pair of headphones and keeps the music it is sent.

    `media` is every packet that arrived, `heard` only what a listener would hear: packets inside a started stream, newer
    than the last one, and none after the music stopped for longer than `quiet` ms without a pause. The first test on a
    real band showed that AirPods Pro 2 play no second song unless the source keeps to these rules. Later they fell silent
    twice after a standstill of one second, and once went on after about 0.6 seconds. Nobody knows more, so these here
    are light sleepers.

    `room`: how many milliseconds of sound they can hold. AirPods Pro 2 play for a split second and then
    fall silent, noise cancelling included, when they get half a second or a second in advance; the 240 ms
    of every other version were fine. With a pause and a new start they came back, once they no longer got so much.
    `broke` counts how often that happened, `broken` says whether it is so right now. None: any amount.
    """

    def __init__(
        self, caps=(0xFF, 0xFF, 2, 53), extra=b'\x08\x00', paired=False, accept_pairing=True, answer=True,
        control=True, silent=False, media_channel=True, volume=30, quiet=750, pause='ok', room=300
    ):
        self.caps, self.extra, self.paired, self.accept_pairing, self.answer, self.control = bytes(
            caps
        ), extra, paired, accept_pairing, answer, control
        self.silent, self.media_channel, self.volume, self.volumes = silent, media_channel, volume, []
        self.config, self.signals, self.media, self.heard = None, [], [], []
        self.quiet, self.pause, self.room, self.most, self.broke = quiet, pause, room, 0, 0
        self.hung_up()
        # every START and every pause: which one, when, and how many packets had been heard by then
        self.clock = lambda: 0
        self.turns = []

    def hung_up(self):
        self.stream, self.last, self.asleep, self.broken, self.until = 'idle', None, False, False, 0

    @property
    def begun(self):
        return [n for what, _, n in self.turns if what == 'start']

    @property
    def ended(self):
        return [t for what, t, _ in self.turns if what == 'pause']

    def hear(self, now, data):
        seq, = struct.unpack('>H', data[2:4])
        self.media.append((now, data))
        newer = self.last is None or 0 < (seq - self.last[1] & 0xFFFF) < 0x8000
        if self.quiet and self.last and now - self.last[0] > self.quiet:
            self.asleep = True
        if self.stream == 'playing' and newer and not self.asleep:
            self.until = max(self.until, now) + data[12] * 128 / 44.1
            self.most = max(self.most, self.until - now)
            if self.room and self.until - now > self.room and not self.broken:
                self.broken = True
                self.broke += 1
            if not self.broken:
                self.heard.append((now, data))
        if newer:
            self.last = (now, seq)

    def reply(self, data):
        assert data[0] & 0x0C == 0, 'fragmented signalling'
        kind, signal, head = data[0] & 3, data[1] & 0x3F, data[0] & 0xF0
        self.signals.append((kind, signal))
        if kind:
            return None
        if self.silent:
            return None
        ok = bytes([head | 2, signal])
        if signal == 1:
            return ok + b'\x08\x08'
        if signal in (2, 12):
            return ok + b'\x01\x00\x07\x06\x00\x00' + self.caps + (self.extra if signal == 12 else b'')
        if signal == 3:
            services, i = {}, 4
            while i < len(data):
                services[data[i]] = data[i + 2:i + 2 + data[i + 1]]
                i += 2 + data[i + 1]
            if self.stream != 'idle':
                return bytes([head | 3, 3, 0, 0x13])
            self.config = services[7][2:]
            self.stream = 'configured'
            return ok
        if signal == 9 and self.pause == 'silent':
            return None
        before, after = {
            6: ('configured', 'open'),
            7: ('open', 'playing'),
            9: ('playing', 'open'),
            8: (self.stream, 'idle'),
            10: (self.stream, 'idle')
        }.get(signal, (self.stream, self.stream))
        if self.stream != before or signal == 9 and self.pause == 'refuse':
            return bytes([head | 3, signal]) + (data[2:3] if signal in (7, 9) else b'') + b'\x31'
        self.stream = after
        if signal in (7, 9):
            self.until = 0
        if signal in (7, 9):
            self.turns.append(('start' if signal == 7 else 'pause', self.clock(), len(self.heard)))
        if signal == 7:
            self.asleep = self.broken = False
        if signal == 7 and self.last:
            self.last = (1 << 40, self.last[1])
        return ok

    def control_reply(self, d):
        """Volume messages: tell the volume when asked, obey when told. A volume of None means the headphones
        know neither.
        """
        if d[0] & 2:
            return None
        assert d[1:3] == b'\x11\x0e' and d[4:9] == b'\x48\0\0\x19\x58' and len(d) == 13 + d[12], d.hex()
        if self.volume is None or d[9] not in (0x31, 0x50):
            return bytes([d[0] | 2]) + d[1:3] + b'\x08' + d[4:]
        if d[9] == 0x50:
            self.volume = d[13]
            self.volumes.append(d[13])
            kind, told = 9, bytes([d[13]])
        else:
            kind, told = 15, bytes([13, self.volume])
        return bytes([d[0] | 2]) + d[1:3] + bytes([kind]) + d[4:11] + bytes([0, len(told)]) + told


class Module(base.Band10):
    LIMIT = 20000000

    @classmethod
    def setUpClass(cls):
        cls.fw = Path(os.environ['CANOPUS_O66_3133']).read_bytes()
        assert hashlib.sha256(cls.fw).hexdigest() == SHA
        cls.loads3, cls.symbols = link(package())
        cls.loads = [x[:2] for x in cls.loads3]

    def setUp(self):
        super().setUp()
        u = self.uc
        # flash cannot be written
        for b in (0x0C000000, 0x2C000000):
            u.mem_protect(b, 0x900000, UC_PROT_READ | UC_PROT_EXEC)
        # what else the band is paired with, and how often somebody wanted to know
        self.also_paired, self.asked_band = (), 0
        self.now, self.serial, self.events, self.work, self.timers = 1000, 0, [], [], {}
        self.pool = {}
        self.frozen_until = 0
        self.files = {}
        self.fds, self.registry, self.screen, self.entry = {}, [], [], None
        self.power, self.scan_mode, self.phone, self.found, self.channels = 4, 0, None, [], {}
        self.busiest = 0
        self.flow_delay = 6
        self.heard = []
        self.lag = 0
        self.owner = False
        self.jobs = {}
        self.hook(SET_PARAM, self.f_set_param)
        self.priority = 103
        [self.uc.mem_write(t + 0x10, bytes([p, p])) for t, p in zip(TASKS, (103, 102, 224, 105))]
        self.w(THIS_TASK, PAGE_TASK)
        self.listener, self.said = None, []
        self.hook(WORK_QUEUE, self.f_work_queue)
        self.hook(TIMER_ADD, lambda: self.fail('a timer of the firmware: it waits while the screen draws'))

        def enqueue():
            self.assertTrue(self.owner, 'the private queue of the Bluetooth task was used from another task')
            self.work.append((self.r(1), self.r(0), 1, self.r(3)))
            return 1

        self.hook(ENQUEUE, enqueue)
        self.hook(
            EXTERNAL,
            lambda: self.work.append((self.r(1), self.r(0), self.w(self.sp()) & 255, self.r(3))) or 0
        )
        for a, fn in (
            (0x0C39547C, self.f_open),
            (0x0C394D10, self.f_close),
            (0x0C3955DC, self.f_read),
            (0x0C395AC6, self.f_write),
            (0x0C395374, self.f_seek),
            (0x0C395AA8, self.f_unlink),
            (0x0C39561C, self.f_rename),
            (0x0C119BA0, lambda: 0),
            (0x0C112E00, lambda: 0x200DBFF0),
            (0x0C0EA200, self.clock),
            (0x0C529320, lambda: self.note('driver', self.string(self.r(0))))
        ):
            self.hook(a, fn)
        self.w(0x200DBFF0, 2)
        at = STUBS
        table = {}
        for name, fields in (('ui', UI), ('time', TIME), ('mem', MEM), ('phone', PHONE)):
            table[name] = 0x200DC100 + 0x100 * len(table)
            for i, f in enumerate(fields):
                self.uc.mem_write(at, b'\x70\x47')
                self.w(table[name] + 4 * i, at | 1)
                self.hook(
                    at, getattr(self, f'{name}_{f}', lambda n=f'{name}.{f}': self.fail('unexpected ' + n))
                )
                at += 4
        self.uc.mem_write(0x200DC080, struct.pack('<I16B', 20, *[9] * 16))
        context = [96, 2, 0x200DC080, 0] + [0] * 20
        context[
            8
        ], context[9], context[18], context[19] = table['mem'], table['time'], table['ui'], table['phone']
        self.uc.mem_write(CTX, struct.pack('<24I', *context))
        self.ticks = {}
        # what the running band already has in place
        self.client()
        self.w(OWNER, 0x200D3000)
        self.w(0x200B7890, 0x200D5000)
        self.w(0x200D5000, 0x200D5100)
        self.w(0x200B7610, 0x200D6000)
        self.w(0x200D6000, 0x200D6100)
        self.w(0x200D6128, 0x200D6200)
        self.w(0x200D6200, 0x0C3B4AD5)
        self.uc.hook_add(UC_HOOK_CODE, lambda *a: self.registry.append(self.r(1)), None, REGISTER, REGISTER)
        self.stock = self.raw(REGISTER, 0x200D2000, STOCK_TABLE)
        self.w(HANDLE, self.stock)
        self.sent.clear()
        self.before = dict(self.blocks)
        self.assertEqual(self.call('canopus_mod_prepare', CTX), 0)

    # --- heap with guards and reuse
    def malloc(self):
        n = self.r(0)
        size = (n + 23) & ~15
        free = self.pool.setdefault(size, [])
        p = free.pop(0) if len(free) > 4 else self.heap
        if p == self.heap:
            self.heap += size
        self.assertLess(self.heap, HEAP + 0x200000 - 0x2000, 'out of memory')
        self.blocks[p] = n
        self.uc.mem_write(p, b'\xcc' * n + b'\xfe' * (size - n))
        return p

    def free(self):
        p = self.r(0)
        if p:
            self.guard(p)
            n = self.blocks.pop(p)
            size = (n + 23) & ~15
            self.uc.mem_write(p, b'\xdd' * size)
            self.pool[size].append(p)
        return 0

    def guard(self, p):
        self.assertIn(p, self.blocks, 'freed something that was not allocated')
        n = self.blocks[p]
        self.assertEqual(
            self.rd(p + n, (n + 23 & ~15) - n).strip(b'\xfe'), b'', f'wrote past a {n}-byte block'
        )

    def alloc(self, data):
        self.uc.reg_write(UC_ARM_REG_R0, len(data))
        p = self.malloc()
        self.uc.mem_write(p, data)
        return p

    def sp(self):
        return self.uc.reg_read(UC_ARM_REG_SP)

    def call(self, name, *args):
        return self.raw(self.symbols[name] & ~1, *args)

    # --- clock, files
    def clock(self):
        self.uc.mem_write(self.r(1), struct.pack('<QI', self.now // 1000, self.now % 1000 * 1000000))
        return 0

    def f_open(self):
        name, flags = self.string(self.r(0)).decode(), self.r(1)
        if flags & 4:
            self.files[name] = b''
        if name not in self.files:
            return -1
        fd = 5 + len(self.fds)
        self.fds[fd] = [name, 0]
        return fd

    def f_close(self):
        self.fds[self.r(0)][1] = None
        return 0

    def f_read(self):
        f = self.fds[self.r(0)]
        b = self.files[f[0]][f[1]:f[1] + self.r(2)]
        f[1] += len(b)
        self.uc.mem_write(self.r(1), b)
        return len(b)

    def f_write(self):
        f = self.fds[self.r(0)]
        b, old = self.rd(self.r(1), self.r(2)), self.files[f[0]]
        self.files[f[0]] = old[:f[1]] + b + old[f[1] + len(b):]
        f[1] += len(b)
        return len(b)

    def f_seek(self):
        f = self.fds[self.r(0)]
        f[1] = [0, f[1], len(self.files[f[0]])][self.w(self.sp())] + self.r(2)
        self.uc.reg_write(UC_ARM_REG_R1, 0)
        return f[1]

    def f_unlink(self):
        return 0 if self.files.pop(self.string(self.r(0)).decode(), None) is not None else -1

    def f_rename(self):
        self.files[self.string(self.r(1)).decode()] = self.files.pop(self.string(self.r(0)).decode())
        return 0

    # --- page service
    def text(self, p, n):
        b = self.rd(p, n + 1)
        self.assertEqual(b[n], 0, 'text not ended')
        return b[:n].decode()

    def ui_set_entry(self):
        self.entry = struct.unpack('<8I', self.rd(self.r(1), 32))
        self.assertEqual(self.r(0), CTX)
        return 0

    def ui_tree_begin(self):
        self.assertEqual(self.r(0), PAGE)
        self.w(self.r(1), TREE)
        self.draft, self.room = [], 0
        return 0

    def row(self, kind, words):
        key, v = self.r(1), struct.unpack(f'<{words}I', self.rd(self.r(2), 4 * words))
        self.assertEqual((self.r(0), v[0]), (TREE, 4 * words))
        texts = [
            self.text(v[i], v[i + 1])
            for i in range(
                1, words - (words - 1) % 2 * (words > 5) - (2 if words == 7 else 3 if words == 8 else 0), 2
            )
        ][:2]
        self.assertTrue(key)
        self.assertNotIn(key, [r[1] for r in self.draft], 'two rows with one key')
        self.room += sum(len(t.encode()) + 1 for t in texts)
        self.assertLessEqual(self.room, 1536)
        self.draft.append((kind, key, *texts, *v[5:]))
        self.assertLessEqual(len(self.draft), 26)
        return 0

    def ui_navigation_page(self):
        return self.row('page', 3)

    def ui_status_row(self):
        return self.row('status', 5)

    def ui_action_row(self):
        return self.row('action', 7)

    def ui_switch_row(self):
        return self.row('switch', 8)

    def ui_end(self):
        return 0

    def ui_tree_commit(self):
        self.screen = self.draft
        return 0

    def ui_tree_abort(self):
        self.fail('the page gave up drawing')

    def ui_post(self):
        cb, user = self.r(1), self.r(2)
        self.at(20, lambda: self.raw(cb & ~1, CTX, user), page=True)
        return 0

    def time_timer_create(self):
        i = len(self.ticks)
        self.ticks[i] = [self.r(1), self.r(3), self.w(self.sp()), False]
        return i

    def time_timer_start(self):
        i = self.r(1)
        self.ticks[i][3] = True
        self.at(self.ticks[i][0], lambda: self.timer_tick(i), page=True)
        return 0

    def time_timer_destroy(self):
        self.ticks[self.r(1)][3] = False
        return 0

    def time_timer_stop(self):
        self.ticks[self.r(1)][3] = False
        return 0

    def time_timer_set_background(self):
        return 0

    def mem_calloc(self):
        return self.alloc(bytes(self.r(1) * self.r(2)))

    def mem_free(self):
        self.give(self.r(1))
        return 0

    # --- the phone behind the Supervisor
    def phone_listen(self):
        self.listener = self.r(1)
        return 0

    def phone_send(self):
        self.assertEqual((self.r(0), self.r(1)), (CTX, 2))
        self.said.append(self.rd(self.r(2), self.r(3)))
        return 0

    def timer_tick(self, i):
        every, cb, user, on = self.ticks[i]
        if on:
            self.raw(cb & ~1, CTX, i, user)
            self.at(every, lambda: self.timer_tick(i), page=True)

    # --- Bluetooth service behind the socket
    def paired(self):
        """The band's own list, the oldest first: (address, class, name)."""
        return [*self.also_paired, *((a, self.kind, b'AirPods Pro') for a, h in self.found if h.paired)]

    kind = 0x240418  # the band forgets what they are when it has called them, and says 0

    def reply(self):
        code, payload, _ = self.sent[-1]
        answer = lambda at, b: self.uc.mem_write(self.packet + at, b)
        if code == 45:
            there = self.paired()
            self.asked_band += 1
            answer(4, bytes(4))
            answer(0x30, struct.pack('<I', len(there)) + b''.join(a for a, _, _ in there))
            return 0
        if code in (76, 77):
            kind, name = next((k, n) for a, k, n in self.paired() if a == payload[:6])
            answer(4, struct.pack('<I', kind)) if code == 77 else answer(0x32, name + b'\0')
            return 0
        answer(4, struct.pack('<i', self.service(code, payload)))
        return 0

    def service(self, code, p):
        who = next((h for a, h in self.found if a == p[:6]), None)
        if code == 27:
            return self.power
        if code == 30:
            self.at(30, lambda: self.tell(1, 1))
            for i, (a, h) in enumerate(self.found):
                self.at(
                    400 + 200 * i,
                    lambda a=a: self.tell(
                        2, (a + b'AirPods Pro'.ljust(66, b'\0') + struct.pack('<Ib3x', 0x240418, -50))
                    )
                )
        if code == 31:
            self.at(40, lambda: self.tell(1, 0))
        if code == 87:
            return 2 if who and who.paired else 0
        if code == 90:
            if p[:6] in [a for a, _, _ in self.also_paired]:
                self.at(120, lambda: self.unpaired(p[:6]))
                return 0
            if not (who and who.paired):
                return 1
            who.paired = False
            self.at(120, lambda: self.tell(9, p[:6], 1, 0))
            return 0
        if code == 89:
            if who.accept_pairing:
                self.at(300, lambda: self.tell(5, p[:6]))
            else:
                self.at(300, lambda: self.tell(9, p[:6], 1, 0))
        if code == 92 and who and p[6]:
            who.paired = True
            self.at(200, lambda: self.tell(9, p[:6], 1, 2))
        if code == 37:
            self.scan_mode = p[0]
        return self.scan_mode if code == 38 else 0

    def unpaired(self, address):
        self.also_paired = tuple(x for x in self.also_paired if x[0] != address)
        self.tell(9, address, 1, 0)

    def tables(self):
        return [self.w(self.w(HANDLE) + 4)] + [t for t in self.registry if CODE <= t < CODE + 0x100000]

    def tell(self, slot, *args):
        """Everyone who registered hears it: the band's own table first, then ours. Each gets the data afresh,
        as it comes in one packet.
        """
        for t in self.tables():
            fn = self.w(t + 4 * slot)
            given = [self.alloc(a.ljust(80, b'\0')) if isinstance(a, bytes) else a for a in args]
            if fn and (t != self.tables()[0] or slot in (5, 9)):
                self.heard.append((slot, t == self.tables()[0]))
                self.as_other(NEWS_TASK, fn & ~1, 0, *given)
            for a, g in zip(args, given):
                self.give(g) if isinstance(a, bytes) else None

    # --- Bluetooth owner task
    frozen_until = 0
    frozen = property(lambda self: self.now < self.frozen_until)

    def block(self, ms):
        """The task stands still, while everybody else goes on and the listener taps. Its work piles up."""
        self.frozen_until = max(self.frozen_until, self.now + ms)
        self.at(ms, lambda: None)

    def as_owner(self, *call):
        if self.frozen:
            self.work.append(('call', call))
            return 0
        self.owner = True
        self.w(THIS_TASK, OWNER_TASK)
        try:
            return self.raw(*call)
        finally:
            self.owner = False
            self.w(THIS_TASK, PAGE_TASK)

    def as_other(self, task, *call):
        self.other = True
        self.w(THIS_TASK, task)
        try:
            return self.raw(*call)
        finally:
            self.other = False
            self.w(THIS_TASK, PAGE_TASK)

    other = napping = False

    def raw(self, address, *args):
        """Runs one call. Whatever no other task does is done by the page's, and that one cannot run while it
        sleeps.
        """
        page = not self.owner and not self.other
        self.assertFalse(page and self.napping, 'the page is asleep')
        result = super().raw(address, *args)
        if page:
            self.assertEqual(
                self.rd(PAGE_TASK + 0x10, 1)[0], 102, "the page's task did not give the music's priority back"
            )
        return result

    def nap(self, ms):
        """The page's task sleeps, and meanwhile the others go on. Its own events wait until it is back."""
        end, saved, top = self.now + ms, self.uc.context_save(), self.top
        self.top, self.napping = self.sp() - 0x200 & ~7, True
        try:
            while True:
                if self.work and not self.frozen:
                    self.step()
                    continue
                due = min((e for e in self.events if not e[3] and e[0] <= end), default=None)
                if due is None:
                    break
                self.events.remove(due)
                heapq.heapify(self.events)
                self.now = max(self.now, due[0])
                due[2]()
        finally:
            self.top, self.napping = top, False
            self.uc.context_restore(saved)
        self.now = max(self.now, end)

    def note(self, *what):
        if what[0] == 'start':
            self.serial += 1
            h = 0x70000 + self.serial
            self.timers[h] = self.now + what[1]
            self.at(
                what[1] + (self.lag if what[1] <= 5 else 0),
                lambda: self.timers.pop(h, None) and self.as_owner(EXPIRE, 0, 0, h)
            )
            return h
        if what[0] == 'stop':
            self.timers.pop(what[1], None)
        self.log.append(what)
        return 0

    def f_work_queue(self):
        """Jobs for the worker above the screen. The delay counts 100 us; a job that still waits is taken back
        first.
        """
        queue, job, run, arg = (self.r(i) for i in range(4))
        ticks, = struct.unpack('<Q', self.rd(self.sp(), 8))
        self.assertEqual(queue, 0, 'the worker that waits while the screen draws')
        self.assertEqual(ticks % 10, 0)
        ms = ticks // 10
        self.assertGreater(ms, 0)
        self.jobs[job] = turn = self.jobs.get(job, 0) + 1
        self.at(
            ms + (self.lag if ms <= 5 else 0),
            lambda: self.jobs[job] == turn and self.as_other(WORKER_TASK, run & ~1, arg)
        )
        return 0

    def f_set_param(self):
        """A task gives itself another priority: the Bluetooth task, and the page's for as long as it has the
        core.
        """
        self.assertFalse(self.other, 'the priority of another task was changed')
        self.assertEqual(self.r(0), 0)
        wanted = self.w(self.r(1))
        self.uc.mem_write((OWNER_TASK if self.owner else PAGE_TASK) + 0x10, bytes([wanted]))
        if self.owner:
            self.priority = wanted
        return 0

    def timers_in_use(self):
        at = next(v for k, v in self.symbols.items() if '6TIMERS' in k)
        return sum(self.w(at + 52 * i + 32) != 0 for i in range(24))

    # page: its task has to do it
    def at(self, delay, fn, page=False):
        self.serial += 1
        heapq.heappush(self.events, (self.now + delay, self.serial, fn, page))

    def step(self):
        if self.work and not self.frozen:
            if self.work[0][0] == 'call':
                self.as_owner(*self.work.pop(0)[1])
                return
            run, owner, event, arg = self.work.pop(0)
            if run == CONNECT:
                self.dial(arg)
            elif run == SEND_PACKET:
                self.packet_out(arg)
            elif run == DISCONNECT:
                self.hang_up(arg)
            else:
                self.as_owner(run & ~1, 1, event, arg)
        else:
            due, _, fn, _ = heapq.heappop(self.events)
            self.now = max(self.now, due)
            fn()

    def until(self, done, ms, why=''):
        limit = self.now + ms
        while not done():
            if (self.frozen or not self.work) and (not self.events or self.events[0][0] > limit):
                self.fail(f'waited {ms} ms for {why or "it"}; screen: {self.show()}')
            self.step()

    def wait(self, ms):
        end = self.now + ms
        self.at(ms, lambda: None)
        self.until(lambda: self.now >= end and (self.frozen or not self.work), ms + 1)

    def give(self, p):
        self.uc.reg_write(UC_ARM_REG_R0, p)
        self.free()

    # --- channels to the headphones
    def dial(self, req):
        psm, = struct.unpack('<H', self.rd(req + 2, 2))
        cb = self.w(req + 12)
        a = self.rd(req + 16, 6)
        h = next((h for x, h in self.found if x == a), None)
        self.give(req)
        cid = 0x40 + len(self.channels)
        self.channels[cid] = [psm, cb, h, True]
        second = psm == 0x19 and any(
            v[0] == 0x19 and v[2] is h and v[3] for c, v in self.channels.items() if c != cid
        )
        if (
            h is None
            or not h.answer
            or getattr(h, 'forgot', False)
            or (psm == 0x17 and not h.control)
            or (second and not h.media_channel)
        ):
            self.at(50, lambda: self.event(cid, 2, struct.pack('<H', cid)))
            self.at(300, lambda: self.closed(cid, 4))
            return
        done = bytearray(120)
        struct.pack_into('<H', done, 72, 1005 if psm == 0x19 else 335)
        struct.pack_into('<H', done, 108, cid)
        self.at(30, lambda: self.event(cid, 2, struct.pack('<H', cid)))
        self.at(80, lambda: self.event(cid, 3, bytes(done)))

    def event(self, cid, number, data):
        if self.channels[cid][3]:
            self.as_owner(self.channels[cid][1] & ~1, number, self.alloc(data))

    def closed(self, cid, reason=0):
        psm, _, h, up = self.channels[cid]
        h and psm == 0x19 and up and h.hung_up()
        self.event(cid, 6, struct.pack('<HH', cid, reason))
        self.channels[cid][3] = False

    def headphones_say(self, h, packet):
        cid = min(c for c, v in self.channels.items() if v[0] == 0x19 and v[2] is h and v[3])
        self.event(cid, 7, struct.pack('<HHHH', 4 + len(packet), 4, cid, 0) + packet)

    # the band gives a reason even then
    def hang_up(self, req):
        cid, = struct.unpack('<H', self.rd(req, 2))
        self.give(req)
        self.assertIn(cid, self.channels)
        self.at(40, lambda: self.closed(cid, 0x16))

    def packet_out(self, buf):
        total, offset, cid = struct.unpack('<HHH', self.rd(buf, 6))
        self.assertGreaterEqual(offset, 16)
        self.assertLessEqual(4 + total, self.blocks[buf])
        data = self.rd(buf + 4 + offset, total - offset)
        self.give(buf)
        psm, _, h, up = self.channels[cid]
        self.assertTrue(up, 'sent on a closed channel')
        if psm == 0x17:
            answer = h.control_reply(data)
            if answer:
                self.at(
                    15, lambda: self.event(cid, 7, struct.pack('<HHHH', 4 + len(answer), 4, cid, 0) + answer)
                )
            return
        if cid != min(c for c, v in self.channels.items() if v[0] == 0x19 and v[2] is h and v[3]):
            self.assertLessEqual(len(data), 1005)
            h.hear(self.now, data)
            self.waiting = getattr(self, 'waiting', 0) + 1
            self.busiest = max(self.busiest, self.waiting)

            def sent():
                self.waiting -= 1
                self.event(cid, 8, bytes(8))

            self.at(self.flow_delay, sent)
            return
        answer = h.reply(data)
        if answer:
            self.at(15, lambda: self.event(cid, 7, struct.pack('<HHHH', 4 + len(answer), 4, cid, 0) + answer))

    # --- the person
    def show(self):
        return ' | '.join(
            f'{r[2]}: {r[3]}' if r[
                0
            ] == 'status' else f'[{r[2]}{" / " + r[3] if r[3] else ""}{" ON" if r[0] == "switch" and r[5] else ""}]'
            for r in self.screen
            if r[0] != 'page'
        )

    def open(self):
        self.assertEqual(self.call('canopus_mod_activate', CTX), 0)
        self.assertEqual(self.raw(self.entry[2] & ~1, CTX, PAGE, 0), 0)

    def press(self, label):
        r = next((r for r in self.screen if r[0] != 'status' and r[2].startswith(label)), None)
        self.assertIsNotNone(r, f'no "{label}" on screen: {self.show()}')
        event = 0x200DE000
        self.uc.mem_write(
            event, struct.pack('<16I', 64, 1, r[1], r[4], 2 if r[0] == 'switch' else 1, *[0] * 11)
        )
        self.assertEqual(self.raw(self.entry[3] & ~1, CTX, PAGE, event, 0), 0)

    def value(self, label):
        rows = [r for r in self.screen if r[0] == 'status']
        words = lambda name: next((r[3] for r in rows if r[2] == name), None)
        # the first row is named after the headphones once there are any
        if label == 'State':
            return rows[0][3] if rows else None
        if label in ('Playing at', 'Gaps'):
            return re.split('[ ,]', words(label) or '')[0] or None
        return words(label)

    def state(self, want, ms=15000):
        self.until(lambda: self.value('State') == want, ms, f'"{want}"')

    def connect(self, headphones, joint=False):
        self.found = [(AIRPODS, headphones)]
        self.open()
        self.press('Start')
        self.state('Not connected')
        if joint:
            self.press('Joint stereo')
        self.press('Search')
        self.until(lambda: 'AirPods Pro' in self.show(), 5000, 'the headphones to show up')
        self.press('AirPods Pro')
        self.state('Ready')
        return headphones

    def play(self, level, seconds):
        self.press(f'Play at {level}')
        self.state('Playing')
        self.wait(int(seconds * 1000))

    def finish(self):
        for p in self.blocks:
            self.guard(p)
        self.assertLess(self.timers_in_use(), 12, 'timers that nobody takes back')


def frames(h):
    """Every SBC frame the headphones got, after checking the packets around them."""
    out, last = [], None
    for _, d in h.media:
        seq, stamp = struct.unpack('>HI', d[2:8])
        count = d[12] & 15
        body = d[13:]
        assert d[0] == 0x80 and d[1] & 0x7F == 96 and len(body) % count == 0, d[:16].hex()
        n = len(body) // count
        if last:
            assert seq == (
                last[0] + 1
            ) & 0xFFFF and stamp == (last[1] + 128 * last[2]) & 0xFFFFFFFF, (seq, stamp, last)
        last = (seq, stamp, count)
        out += [body[i:i + n] for i in range(0, len(body), n)]
    return out
