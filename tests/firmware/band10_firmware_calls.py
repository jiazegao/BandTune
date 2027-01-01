#!/usr/bin/env python3
"""Run the compiled Band 10 3.1.33 backend against the firmware's own code.

The backend is built for the band and executed in Unicorn together with the
exact image. Only the heap, locks, operating-system timers, the message socket
and the memory routines in the chip's ROM are modelled. This checks addresses, argument order and layouts. It says
nothing about the radio, scheduling or a physical band.

usage: band10_firmware_calls.py   (needs CANOPUS_O66_3133 = path of vela_ap.bin)
"""
import hashlib, os, re, shutil, struct, subprocess, unittest
from pathlib import Path
from unicorn import Uc, UcError, UC_ARCH_ARM, UC_MODE_THUMB, UC_MODE_MCLASS, UC_HOOK_CODE, UC_HOOK_MEM_INVALID
from unicorn.arm_const import *

ROOT = Path(__file__).resolve().parents[2]
SHA = 'f8d5e314c6297e43d24078c5dc1f3b7205612d9a49f8d29d2ec45a2f959b9df7'
TRIPLE = 'thumbv8m.main-none-eabi'
CODE, HEAP, STACK, DONE = 0x1C200000, 0x3C600000, 0x3C7FF000, 0x1C2FF000
CB, CB2 = 0x1C2F0100, 0x1C2F0200  # addresses that stand for module callbacks
MALLOC, FREE = 0x0C121DC8, 0x0C11EEE8
LOCK, UNLOCK, TIMER_START, TIMER_STOP = 0x0C3C82FC, 0x0C3C8308, 0x0C3C8DCC, 0x0C3C8DB0
SEND, WAIT, SEND_SOCKET = 0x0C5123F0, 0x0C1C2CB8, 0x0C5107EC
TASKS, TASK_COUNT = 0x20093728, 0x2009370C
QUEUE_LIST, TIMER_LIST, CLIENT, HANDLE, OWNER = 0x200B7894, 0x200B78B0, 0x2009CEEC, 0x2009CBD4, 0x200B7864
STOCK_TABLE = 0x2C782CEC
WD_START, HPWORK, LPWORK = 0x0C0E9AE4, 0x20093210, 0x200936E0


def build():
    out = Path(os.environ.get('BAND10_TEST_OUT', ROOT / 'build/firmware-tests'))
    out.mkdir(parents=True, exist_ok=True)
    # machine code, not rustc's own in-between form
    env = dict(os.environ, CARGO_TARGET_DIR=str(out / 'cargo'), CARGO_PROFILE_RELEASE_LTO='off')
    subprocess.run(
        [
            'cargo', 'build', '-q', '--manifest-path', str(ROOT / 'Cargo.toml'), '--release', '--target',
            TRIPLE, '-p', 'band10-firmware'
        ],
        check=True,
        env=env
    )
    deps = out / 'cargo' / TRIPLE / 'release'
    source = Path(__file__).with_suffix('.rs')
    archive = out / 'backend.a'
    subprocess.run(
        [
            'rustc',
            str(source),
            '--edition',
            '2024',
            '--crate-type',
            'staticlib',
            '--target',
            TRIPLE,
            '-C',
            'opt-level=z',
            '-C',
            'panic=abort',
            '-C',
            'target-cpu=cortex-m33',
            '--extern',
            f'band10_firmware={deps}/libband10_firmware.rlib',
            *[x for d in [deps / 'deps', *deps.glob('build/*/*/out')] for x in ('-L', f'dependency={d}')],
            '-o',
            str(archive)
        ],
        check=True
    )
    names = re.findall(r'^entry!\((test_\w+)\(', source.read_text(), re.M)
    script = out / 'backend.ld'
    script.write_text(
        'ENTRY(test_identity)\nSECTIONS { . = %#x; .text : { *(.text*) } .rodata : { *(.rodata*) } .data : { *(.data*) } .bss : { *(.bss*) *(COMMON) } }\n'
        % CODE
    )
    elf = out / 'backend.elf'
    subprocess.run(
        [
            shutil.which('ld.lld'), '-T', str(script), '--gc-sections', '-o', str(elf),
            *['--undefined=' + n for n in names], str(archive)
        ],
        check=True
    )
    d = elf.read_bytes()
    shoff, = struct.unpack_from('<I', d, 32)
    size, count = struct.unpack_from('<HH', d, 46)
    sections = [struct.unpack_from('<10I', d, shoff + n * size) for n in range(count)]
    loads, symbols = [], {}
    for s in sections:
        _, kind, flags, addr, at, length, link, _, _, stride = s
        if flags & 2 and length:
            loads.append((addr, bytes(length) if kind == 8 else d[at:at + length]))
        if kind == 2:
            text = d[sections[link][4]:sections[link][4] + sections[link][5]]
            for i in range(at, at + length, stride):
                name, value = struct.unpack_from('<II', d, i)
                n = text[name:].split(b'\0', 1)[0].decode()
                if n in names:
                    symbols[n] = value
    assert len(symbols) == len(names), set(names) - set(symbols)
    return loads, symbols


class Band10(unittest.TestCase):
    LIMIT = 400000  # instructions one call may take
    top = STACK - 0x100  # where the stack of the next call begins

    @classmethod
    def setUpClass(cls):
        cls.fw = Path(os.environ['CANOPUS_O66_3133']).read_bytes()
        assert hashlib.sha256(cls.fw).hexdigest() == SHA
        cls.loads, cls.symbols = build()

    def setUp(self):
        self.uc = u = Uc(UC_ARCH_ARM, UC_MODE_THUMB | UC_MODE_MCLASS)
        u.ctl_set_cpu_model(UC_CPU_ARM_CORTEX_M33)
        for base in (0x0C000000, 0x2C000000):
            u.mem_map(base, 0x900000)
            u.mem_write(base + 0xA0000, self.fw)
        u.mem_map(0x20000000, 0x200000)
        u.mem_map(CODE, 0x100000)
        u.mem_map(HEAP, 0x200000)
        # what the start-up code copies: initialised data from flash into RAM
        at = 0x0C7B84F0 - 0x0C0A0000
        u.mem_write(0x2007EAC8, self.fw[at:at + 0x20092ED4 - 0x2007EAC8])
        for a, b in self.loads:
            u.mem_write(a, b)
        u.mem_write(DONE, b'\xfe\xe7')
        u.mem_write(CB, b'\x70\x47')
        u.mem_write(CB2, b'\x70\x47')
        self.heap, self.blocks, self.freed, self.log, self.sent, self.answer, self.bad, self.fail_send = HEAP + 0x1000, {}, [], [], [], 0, None, False
        self.hook(MALLOC, self.malloc)
        self.hook(FREE, self.free)
        self.hook(LOCK, lambda: self.note('lock'))
        self.hook(UNLOCK, lambda: self.note('unlock'))
        # mutexes
        for a in (0x0C1C13BC, 0x0C1C13D8, 0x0C1193A2, 0x0C0E9630):
            self.hook(a, lambda: 0)
        self.hook(0x0C2665F0, lambda: 4)  # random number
        self.hook(TIMER_START, lambda: self.note('start', self.r(0)) or 0x5150)
        self.hook(TIMER_STOP, lambda: self.note('stop', self.r(0)))
        self.hook(SEND, self.send)
        self.hook(SEND_SOCKET, self.send_socket)
        self.hook(WAIT, self.reply)
        # memset, memcpy and strlen live in the chip ROM, which is not in the image
        for a, fn in (
            (0x0C4E10A8, self.memset),
            (0x0C4E1208, self.memcpy),
            (0x0C4E0F80, lambda: len(self.string(self.r(0))))
        ):
            self.hook(a, fn)
        u.hook_add(UC_HOOK_MEM_INVALID, self.invalid)
        self.w(0x200B7868, 0x200D1000)
        self.w(0x200B78A4, 0x200D1020)
        self.w(0x200B75C4, 0x200D1040)
        self.w(0x200B78A8, 3)

    # --- machine helpers
    def invalid(self, uc, kind, address, size, value, _):
        self.bad = (hex(uc.reg_read(UC_ARM_REG_PC)), hex(address))
        return False

    def r(self, n):
        return self.uc.reg_read(UC_ARM_REG_R0 + n)

    def rd(self, a, n):
        return bytes(self.uc.mem_read(a, n))

    def w(self, a, v=None):
        if v is None:
            return struct.unpack('<I', self.rd(a, 4))[0]
        self.uc.mem_write(a, struct.pack('<I', v))

    def note(self, *what):
        self.log.append(what)
        return 0

    def hook(self, address, fn):
        def run(uc, at, size, _):
            value = fn()
            uc.reg_write(UC_ARM_REG_R0, (value or 0) & 0xFFFFFFFF)
            uc.reg_write(UC_ARM_REG_PC, uc.reg_read(UC_ARM_REG_LR) | 1)

        return self.uc.hook_add(UC_HOOK_CODE, run, None, address, address)

    def memset(self):
        self.uc.mem_write(self.r(0), bytes([self.r(1) & 255]) * self.r(2))
        return self.r(0)

    def memcpy(self):
        self.uc.mem_write(self.r(0), self.rd(self.r(1), self.r(2)))
        return self.r(0)

    def string(self, a):
        return self.rd(a, 256).split(b'\0', 1)[0]

    def malloc(self):
        n = self.r(0)
        p = self.heap
        self.heap += (n + 15) & ~7
        self.blocks[p] = n
        self.uc.mem_write(p, b'\xcc' * n)
        return p

    def free(self):
        p = self.r(0)
        if p:
            self.assertIn(p, self.blocks, 'freed something that was not allocated')
            del self.blocks[p]
            self.freed.append(p)
        return 0

    def raw(self, address, *args):
        u = self.uc
        sp = self.top
        self.bad = None
        for i, v in enumerate(args[:4]):
            u.reg_write(UC_ARM_REG_R0 + i, v & 0xFFFFFFFF)
        for i, v in enumerate(args[4:]):
            self.w(sp + 4 * i, v & 0xFFFFFFFF)
        u.reg_write(UC_ARM_REG_SP, sp)
        u.reg_write(UC_ARM_REG_LR, DONE | 1)
        try:
            u.emu_start(address | 1, DONE, count=self.LIMIT)
        except Exception as e:
            self.fail(f'{e} at {self.bad}')
        self.assertEqual(u.reg_read(UC_ARM_REG_PC) & ~1, DONE, 'did not return')
        self.assertEqual(u.reg_read(UC_ARM_REG_SP), sp)
        return self.r(0)

    def rust(self, name, *args):
        return self.raw(self.symbols['test_' + name], *args)

    def walk(self, head, link):
        out, p = [], self.w(head)
        while p:
            out.append(p)
            p = self.w(p - link)
        return out

    # --- message socket: record the request, then answer it
    def send(self):
        if self.fail_send:
            return 0
        p, n = self.r(1), self.r(2)
        self.packet = p
        self.sent.append((struct.unpack('<H', self.rd(p, 2))[0], self.rd(p + 44, 16), n))
        return n

    def reply(self):
        self.answer(self.packet) if callable(self.answer) else self.uc.mem_write(
            self.packet + 4, struct.pack('<I', self.answer)
        )
        return 0

    def send_socket(self):
        self.assertEqual(self.r(0), 0x200D2C40, 'not the client connection')
        part = self.w(self.r(1) + 8)
        self.assertEqual(self.w(self.r(1) + 12), 1)
        for i in (1, 2):
            self.uc.reg_write(UC_ARM_REG_R0 + i, self.w(part + 4 * i - 4))
        return self.send()

    def client(self, owner=b'miwear_bluetooth', kind=9):
        """The Bluetooth client, and two programs that both have a file 18; only one of them is the client's
        connection.
        """
        c = 0x200D2000
        self.w(CLIENT, c)
        self.w(c + 0x2C, 18)
        self.w(TASKS, 0x200D2200)
        self.w(TASK_COUNT, 3)
        for i, (name, node, socket) in enumerate(((b'miwear', 5, 0), (owner, kind, 0x200D2C40))):
            task, group, row, inode = 0x200D2800 + 0x100 * i, 0x200D2400 + 0x100 * i, 0x200D2A00 + 0x100 * i, 0x200D2C00 + 0x20 * i
            self.w(0x200D2204 + 4 * i, task)
            self.w(task + 8, group)
            self.uc.mem_write(task + 0x98, name + b'\0')
            self.w(group + 0x58, 3)
            self.w(group + 0x5C, group + 0x80)
            self.w(group + 0x88, row)
            for at, v in ((0x40, 0x442), (0x44, 1), (0x50, inode), (0x54, socket)):
                self.w(row + at, v)
            self.uc.mem_write(inode + 0xE, struct.pack('<H', node))
        self.file = 0x200D2B40
        return c

    def test_identity(self):
        self.assertEqual(self.rust('identity'), 1)
        self.uc.mem_write(0x0C64D8F9, b'3.1.34')
        self.assertEqual(self.rust('identity'), 0)

    def test_buffer_layout_matches_what_the_module_reads(self):
        for n, h in ((0, 0), (16, 12), (603, 12), (608, 12)):
            p = self.rust('buffer', n, h)
            total, offset = struct.unpack('<HH', self.rd(p, 4))
            self.assertEqual((total - offset, offset, self.blocks[p]), (n, h + 4, n + h + 10))
            self.assertEqual(self.rust('payload', p), p + 4 + offset)
            self.assertLessEqual(4 + offset + n, self.blocks[p])
            self.rust('free', p)
        self.assertEqual(self.blocks, {})

    # --- timers: the backend's own table, the firmware's real queue of jobs for "hpwork", and its real queue
    # of calls for the Bluetooth owner
    def timer_calls(self):
        """Hooks what the timer is for, and the system's clock; returns the list of calls."""
        got = []
        self.hook(CB, lambda: got.append((self.r(0), self.r(1), self.r(2))))
        sp = lambda i: self.w(self.uc.reg_read(UC_ARM_REG_SP) + 4 * i)
        self.hook(WD_START, lambda: self.note('delay', self.r(0), self.r(2) | self.r(3) << 32, sp(0), sp(1)))
        self.ring = self.rust('alloc', 0x198)
        self.uc.mem_write(self.ring, bytes(0x198))
        self.w(0x200B789C, self.ring)
        self.w(OWNER, 0x200D4000)
        return got

    def arm_timer(self):
        token = self.rust('alloc', 8)
        h = self.rust('timer', 0x200D4000, CB | 1, token)
        self.assertTrue(h)
        what, job, ticks, ended, again = self.log[-1]
        # 17 ms; what the firmware calls when the delay is over
        self.assertEqual((what, ticks, ended, again), ('delay', 170, 0x0C0E9769, job))
        return token, h, job

    def end_timer(self, job):
        """The delay is over: the firmware puts the job into the queue of "hpwork" (0x20093210), which does
        what 0x0c0f003c does.
        """
        self.raw(0x0C0E9768, job)
        self.assertEqual((self.w(HPWORK), self.w(LPWORK)), (job, 0))
        run, h = self.w(job + 0x18), self.w(job + 0x1C)
        [self.w(a, 0) for a in (HPWORK, HPWORK + 4, job + 0x18)]
        self.raw(run & ~1, h)

    def passed_on(self):
        n = self.rd(self.ring + 5, 1)[0]
        return [struct.unpack('<4IB', self.rd(self.ring + 8 + 20 * i, 17)) for i in range(n)]

    def test_a_timer_ends_on_the_worker_above_the_screen(self):
        got = self.timer_calls()
        token, h, job = self.arm_timer()
        self.end_timer(job)
        self.assertEqual(got, [], 'called on the worker')
        (owner, given, run, _, event), = self.passed_on()
        self.assertEqual((owner, given, event), (0x200D4000, h, 3))
        self.raw(run & ~1, owner, event, given)  # the callback owns its argument
        self.assertEqual(got, [(0x200D4000, 3, token)])
        self.assertIn(token, self.blocks)
        self.raw(run & ~1, owner, event, given)
        self.assertEqual(len(got), 1, 'called twice')
        self.assertNotIn('start', [x[0] for x in self.log])

    def test_a_cancelled_timer_calls_nobody(self):
        got = self.timer_calls()
        slot = 0x200D4800
        for late in (False, True):  # cancelled before its time, or after the worker has passed it on
            token, h, job = self.arm_timer()
            late and self.end_timer(job)
            self.w(slot, h)
            self.rust('cancel', slot)
            self.assertEqual(self.w(slot), 0)
            self.assertNotIn(token, self.blocks)
            late or self.end_timer(job)
            for owner, given, run, _, event in self.passed_on():
                self.raw(run & ~1, owner, event, given)
        self.assertEqual(got, [])
        freed = len(self.freed)
        self.rust('cancel', slot)
        self.w(slot, h)
        self.rust('cancel', slot)
        self.assertEqual(len(self.freed), freed)

    def test_the_place_of_a_cancelled_timer_is_used_again(self):
        got = self.timer_calls()
        _, old, first = self.arm_timer()
        slot = 0x200D4800
        self.w(slot, old)
        self.rust('cancel', slot)
        token, h, job = self.arm_timer()
        self.assertEqual(job, first)
        self.assertNotEqual(h, old)
        self.w(slot, old)
        self.rust('cancel', slot)
        self.assertIn(token, self.blocks, 'the old handle ended the new timer')
        self.end_timer(job)
        for owner, given, run, _, event in self.passed_on():
            self.raw(run & ~1, owner, event, given)
        self.assertEqual(got, [(0x200D4000, 3, token)])

    def test_bluetooth_switched_off_drops_timers(self):
        got = self.timer_calls()  # before it ends
        token, _, job = self.arm_timer()
        self.w(OWNER, 0)
        self.end_timer(job)
        self.assertEqual(self.passed_on(), [])
        self.assertNotIn(token, self.blocks)
        self.w(OWNER, 0x200D4000)  # on its way: 0x0c4d2126
        token, _, job = self.arm_timer()
        self.end_timer(job)
        (_, given, _, drop, _), = self.passed_on()
        self.raw(drop & ~1, 0, 0xCC, given)
        self.assertNotIn(token, self.blocks)
        token, _, job = self.arm_timer()  # nobody takes calls any more: 0x0c3b3e60
        lock = self.w(0x200B7868)
        self.w(0x200B7868, 0)
        self.end_timer(job)
        self.assertNotIn(token, self.blocks)
        self.w(0x200B7868, lock)
        self.assertEqual(got, [])

    def test_a_full_table_of_timers(self):
        self.timer_calls()
        armed = [self.arm_timer() for _ in range(24)]
        self.assertEqual(len({job for _, _, job in armed}), 24)
        token = self.rust('alloc', 8)
        self.assertEqual(self.rust('timer', 0x200D4000, CB | 1, token), 0)
        self.assertIn(token, self.blocks)
        slot = 0x200D4800
        self.w(slot, armed[7][1])
        self.rust('cancel', slot)
        self.assertEqual(self.arm_timer()[2], armed[7][2])

    def test_external_queue(self):
        ring = self.rust('alloc', 0x198)
        self.uc.mem_write(ring, bytes(0x198))
        self.w(0x200B789C, ring)
        arg = self.rust('alloc', 4)
        self.rust('queue', 0x200D4000, CB | 1, arg)
        self.assertEqual(
            struct.unpack('<4IB', self.rd(ring + 8, 17)), (0x200D4000, arg, CB | 1, 0x0C3B0C39, 7)
        )
        self.assertIn(('unlock',), self.log)
        self.raw(0x0C3B0C38, 0, 221, arg)  # the cancel routine frees the argument
        self.assertNotIn(arg, self.blocks)

    def queued(self):
        return [struct.unpack('<4I', self.rd(n, 16)) for n in self.walk(QUEUE_LIST, 4)]

    def test_connect_submit_disconnect_are_queued_for_the_owner(self):
        self.w(OWNER, 0x200D3000)
        self.assertEqual(self.rust('owner'), 0x200D3000)
        request = self.rust('alloc', 68)
        self.uc.mem_write(request, bytes(68))
        ring = self.rust('alloc', 0x198)
        self.uc.mem_write(ring, bytes(0x198))
        self.w(0x200B789C, ring)
        self.assertNotEqual(self.rust('connect', request), 0)
        # a page may ask at any time: the request goes through the locked ring that wakes the owner, and only
        # the owner touches its own queue
        self.assertEqual(self.w(QUEUE_LIST), 0)
        owner, arg, run, cancel, event = struct.unpack('<4IB', self.rd(ring + 8, 17))
        self.assertEqual((owner, arg, cancel), (0x200D3000, request, 0x0C3B0C39))
        self.assertIn(('unlock',), self.log)
        self.raw(run, 1, event, arg)
        self.assertEqual(self.rd(request + 2, 2), b'\x19\0')
        self.assertEqual(self.rd(request + 52, 4), b'\0\x04\x01\0')
        buffer = self.rust('buffer', 20, 12)
        self.rust('submit', buffer, 0x41)
        self.assertEqual(self.w(buffer + 4) & 0xFFFF, 0x41)
        gone = self.rust('alloc', 4)
        self.rust('disconnect', gone)
        q = self.queued()
        self.assertEqual(
            [(a, b) for a, b, _, _ in q], [(0x200D3000, request), (0x200D3000, buffer), (0x200D3000, gone)]
        )
        self.assertEqual([c for _, _, c, _ in q], [0x0C3C3B69, 0x0C3C41A9, 0x0C3C6CE1])
        self.assertEqual({d for _, _, _, d in q}, {0x0C3B0C39})

    def test_connect_handler_reads_our_request_and_confirms_the_channel(self):
        link, chan, request = 0x200D4200, 0x200D4400, 0x200D4000
        got = []
        self.w(OWNER, 0x200D3000)
        self.w(request + 12, CB | 1)
        self.uc.mem_write(request + 16, b'ABCDEF\0\0')
        self.uc.mem_write(request + 2, b'\x19\0')
        self.uc.mem_write(request + 52, b'\0\x04\x01\0')
        self.w(chan, link)
        self.w(chan + 0x14, CB | 1)
        self.uc.mem_write(chan + 0x74, struct.pack('<H', 0x4242))
        self.w(link + 8, 1)
        self.hook(0x0C3C1F88, lambda: self.assertEqual(self.rd(self.r(0), 6), b'ABCDEF') or link)
        self.hook(
            0x0C3C1B6C, lambda: self.assertEqual((self.r(1), self.r(2), self.r(3)), (CB | 1, 0x19, 1)) or chan
        )
        self.hook(0x0C3C008C, lambda: 0)
        self.hook(0x0C3C3B50, lambda: 0)
        # our 1024-byte receive limit
        self.hook(CB, lambda: got.append((self.r(0), struct.unpack('<H', self.rd(self.r(1), 2))[0])))
        self.raw(0x0C3C3B68, 0, 0, request)
        self.assertEqual(got, [(2, 0x4242)])
        self.assertEqual(struct.unpack('<HH', self.rd(chan + 0x34, 4)), (0x400, 1))

    def test_connected_event_has_channel_and_limit_where_the_module_reads_them(self):
        chan, link, got = 0x200D4400, 0x200D4200, []
        self.w(chan, link)
        self.w(chan + 0x14, CB | 1)
        self.uc.mem_write(chan + 0x44 + 0x1C, struct.pack('<H', 1008))
        self.uc.mem_write(chan + 0x74, struct.pack('<HH', 0x4242, 0x4141))
        self.hook(0x0C3C43B0, lambda: 0)
        self.hook(CB, lambda: got.append((self.r(0), self.r(1))))
        self.raw(0x0C3C44B8, chan, 1)
        self.assertEqual(got, [])
        self.raw(0x0C3C44B8, chan, 2)
        (event, p), = got
        self.assertEqual((event, self.blocks[p]), (3, 120))
        self.assertEqual(self.rust('channel', p), 0x42420000 | 1008)

    def test_service_records_publish_and_withdraw(self):
        root, table = 0x200D5000, 0x200D5100
        self.w(0x200B7890, root)
        self.w(root, table)
        before = dict(self.blocks)
        a, b = self.rust('sdp', 0), self.rust('sdp', 1)
        self.assertTrue(a and b and a != b)
        records = self.walk(table + 8, 4)
        self.assertEqual(len(records), 2)
        seen = {}
        for rec in records:
            attrs = {}
            for n in self.walk(rec, 4):
                i, l = struct.unpack('<HH', self.rd(n, 4))
                attrs[i] = self.rd(n + 4, l)
            self.assertEqual(sorted(attrs), [0, 1, 4, 5, 9, 0x100, 0x311])
            self.assertEqual(list(attrs), sorted(attrs))
            self.assertEqual(attrs[0][0], 0x0A)
            seen[int.from_bytes(attrs[0][1:5], 'big')] = attrs
        self.assertEqual(set(seen), {a, b})
        self.assertEqual(seen[a][1], bytes.fromhex('350319110a'))
        self.assertEqual(seen[a][4].hex(), '35103506190100090019350619110d090103'[:36])
        self.assertEqual(seen[b][1][-2:], b'\x11\x0c')
        # asked again, the band keeps the records that it has
        self.assertEqual((self.rust('sdp', 1), self.rust('sdp', 0)), (b, a))
        self.assertEqual(self.walk(table + 8, 4), records)
        self.rust('sdp_remove', a)
        self.assertEqual(len(self.walk(table + 8, 4)), 1)
        # only the one that is missing comes back
        c = self.rust('sdp', 0)
        self.assertEqual((self.rust('sdp', 1), len(self.walk(table + 8, 4))), (b, 2))
        self.rust('sdp_remove', c)
        self.rust('sdp_remove', b)
        self.assertEqual((self.walk(table + 8, 4), self.blocks), ([], before))
        self.rust('sdp_remove', a)

    def test_receive_hook_needs_the_stock_handler_in_place(self):
        self.assertEqual(self.rust('hook', CB | 1) & 1, 0)
        owner, state, cell = 0x200D6000, 0x200D6100, 0x200D6200
        self.w(0x200B7610, owner)
        self.assertEqual(self.rust('hook', CB | 1) & 1, 0)
        self.w(owner, state)
        self.assertEqual(self.rust('hook', CB | 1) & 1, 0)
        self.w(state + 0x28, cell)  # someone else's hook stays
        self.w(cell, 0x0C123457)
        self.assertEqual(self.rust('hook', CB | 1) & 1, 0)
        self.assertEqual(self.w(cell), 0x0C123457)
        self.w(cell, 0x0C3B4AD5)
        self.assertEqual(self.rust('hook', CB | 1) & 1, 1)
        self.assertEqual(self.w(cell), CB | 1)
        self.assertEqual(self.rust('hook', CB | 1) & 1, 1)

    def test_requests_carry_the_right_number_and_payload(self):
        self.client()
        a = 0x200D7000
        self.uc.mem_write(a, b'\x01\x02\x03\x04\x05\x06')
        addr = b'\x01\x02\x03\x04\x05\x06'
        for call, code, payload in (
            (('search', 20), 30, struct.pack('<I', 20)),
            (('search_stop',), 31, b''),
            (('scan', 2, 1), 37, b'\x02\x01'),
            (('get_scan',), 38, b''),
            (('state',), 27, b''),
            (('pair', a), 89, addr + b'\x01'),
            (('remove', a), 90, addr + b'\x01'),
            (('bond_state', a), 87, addr + b'\x01'),
            (('reply', a, 1), 92, addr + b'\x01'),
            (('reply', a, 0), 92, addr + b'\0'),
            (('display', a, 1), 93, addr + b'\x01\x01')
        ):
            with self.subTest(call=call):
                self.sent.clear()
                self.answer = 2
                result = self.rust(*call)
                (c, p, n), = self.sent
                self.assertEqual((c, p[:len(payload)], n, result), (code, payload, 612, 2))
        self.sent.clear()  # not bondable cannot be asked for
        self.assertNotEqual(self.rust('scan', 2, 0), 0)
        self.assertEqual(self.sent, [])

    def test_requests_use_the_connection_of_the_program_that_owns_it(self):
        # Pages run in "miwear": sending by file number from there reaches some other file.
        self.client()
        self.answer = 4
        self.assertEqual(self.rust('state'), 4)
        self.assertEqual((self.w(self.file + 4), self.w(0x200D2000 + 0x44)), (1, 0))
        for setup in (dict(owner=b'miwear_bluetoot'), dict(owner=b'miwear_bluetooth2'), dict(kind=5)):
            with self.subTest(setup):
                self.client(**setup)
                self.sent.clear()
                self.assertEqual(
                    (self.rust('state'), self.rust('search', 20), self.rust('bond_state', 0x200D7000)),
                    (0, 1, 0)
                )
                self.assertEqual((self.sent, self.w(self.file + 4), self.w(0x200D2000 + 0x44)), ([], 1, 0))
        self.client()  # past the end of its table
        self.w(0x200D2000 + 0x2C, 24)
        self.assertEqual(self.rust('state'), 0)

    def test_bond_state_when_the_service_does_not_answer(self):
        self.assertEqual(self.rust('bond_state', 0x200D7000), 0)  # no client yet
        self.assertEqual(self.sent, [])
        self.client()
        self.fail_send = True
        self.assertEqual(self.rust('bond_state', 0x200D7000), 0)
        self.assertEqual(self.sent, [])

    def test_paired_devices_are_asked_for_as_the_firmware_does_it(self):
        """Who, what kind, and which name. The band's own functions send the same and read the same out of the
        same answer.
        """
        c = self.client()  # its way to ask for memory
        out, own, a = 0x200D7000, 0x200D7200, 0x200D7400
        devices = [bytes([n, 2, 3, 4, 5, 6]) for n in range(1, 9)]
        self.uc.mem_write(a, devices[0])
        self.hook(CB, lambda: self.w(self.r(0), 0x200D7600) or 1)

        def paired(n, status=0):
            return lambda p: self.uc.mem_write(p + 4, struct.pack('<I', status)) or self.uc.mem_write(
                p + 0x30, struct.pack('<I', n) + b''.join(devices[:n])
            )

        for n in (0, 1, 3, 6, 8):
            with self.subTest(paired=n):
                self.answer = paired(n)
                self.uc.mem_write(out, b'\xee' * 48)
                self.sent.clear()
                got = self.rust('paired', out)
                (code, payload, size), = self.sent
                self.assertEqual((code, payload[:1], size, got), (45, b'\1', 612, min(n, 6)))
                self.assertEqual(
                    self.rd(out, 48),
                    b''.join(devices[:n][-6:]).ljust(48, b'\xee'),
                    'the newest ones, in their order, and nothing behind them'
                )
                self.sent.clear()
                self.uc.mem_write(own, bytes(8))
                self.raw(0x0C4C70FC, c, 1, own, own + 4, CB | 1)
                (code, payload, size), = self.sent
                self.assertEqual((code, payload[:1], size, self.w(own + 4)), (45, b'\1', 612, n))
                if n:
                    self.assertEqual(self.rd(self.w(own), 6 * n), b''.join(devices[:n]))
        for bad in (
            paired(3, 1),
            lambda p: self.uc.mem_write(p + 4, struct.pack('<I', 0)) or self.uc.mem_write(
                p + 0x30, struct.pack('<I', 94)
            )
        ):
            self.answer = bad
            self.assertEqual(self.rust('paired', out), 0)
        self.answer = 0x240418
        self.sent.clear()
        self.assertEqual(self.rust('class', a), 0x240418)
        self.assertEqual(self.raw(0x0C4C72FA, c, a), 0x240418)
        (x, y) = self.sent
        self.assertEqual((x[0], x[1][:6]), (77, devices[0]))
        self.assertEqual(x[1][:6], y[1][:6])
        self.assertEqual(x[0], y[0])
        for name in (b'AirPods Pro', '小米耳机'.encode(), b'', b'x' * 64):
            with self.subTest(name=name):
                self.answer = lambda p: self.uc.mem_write(p + 0x32, name + b'\0')
                self.uc.mem_write(out, bytes(80))
                self.uc.mem_write(own, bytes(80))
                self.sent.clear()
                n = self.rust('name', a, out, 64)
                self.assertEqual(self.rd(out, n), name)
                self.raw(0x0C51BB08, c, a, own, 64)
                (x, y) = self.sent
                self.assertEqual((x[0], x[1][:6]), (76, devices[0]))
                self.assertEqual((x[0], x[1][:6]), (y[0], y[1][:6]))
                self.assertEqual(self.rd(own, 64).split(b'\0')[0], name)
        self.answer = lambda p: self.uc.mem_write(p + 0x32, b'AirPods Pro\0')
        self.uc.mem_write(out, b'\xee' * 16)
        self.assertEqual(self.rust('name', a, out, 4), 4)
        self.assertEqual(self.rd(out, 5), b'AirP\xee')
        self.fail_send = True
        self.sent.clear()
        self.assertEqual(
            (self.rust('paired', out), self.rust('class', a), self.rust('name', a, out, 64)),
            (0xFFFFFFFF, 0, 0)
        )
        self.assertEqual(self.sent, [])

    def test_the_phone_that_the_band_belongs_to(self):
        """Where the firmware itself reads it: its save_bond_info writes this address into the log first of
        all, as bonded_bt_addr.
        """
        out, phone = 0x200D7000, bytes.fromhex('010000eeffc0')
        self.uc.mem_write(0x2009CD42, phone)
        self.rust('phone', out)
        self.assertEqual(self.rd(out, 6), phone)
        said = []
        self.hook(
            0x0C119BA0,
            lambda: said.append(
                (self.string(self.r(1)), self.string(self.w(self.uc.reg_read(UC_ARM_REG_SP))))
            )
        )
        try:
            self.raw(0x0C1D3978)
        # it goes on to talk to services that are not there
        except (AssertionError, UcError):
            pass
        self.assertIn(b'bonded_bt_addr', said[0][0])
        self.assertEqual(said[0][1].lower().replace(b':', b''), phone[::-1].hex().encode())

    def test_pair_filter_swaps_only_the_request_slot(self):
        c = self.client()
        self.assertEqual(self.rust('filter', CB2 | 1), 0)
        node = self.rust('register', c, STOCK_TABLE)
        self.assertEqual((self.w(node), self.w(node + 4)), (0, STOCK_TABLE))
        self.w(HANDLE, node)
        new = self.rust('filter', CB2 | 1)
        self.assertLess(new, 0xFFFF0000)
        self.assertNotEqual(new, node)
        self.assertEqual(self.w(HANDLE), new)
        self.assertNotIn(node, self.blocks)
        mirror = self.w(new + 4)
        stock = struct.unpack('<15I', self.rd(STOCK_TABLE, 60))
        copy = struct.unpack('<17I', self.rd(mirror, 68))
        # never dropped the list, so no request 50
        self.assertEqual(copy, stock[:5] + (CB2 | 1,) + stock[6:] + (0, 0))
        self.assertEqual([s[0] for s in self.sent], [49])
        self.w(HANDLE, new)  # a second swap is refused
        self.assertEqual(self.rust('filter', CB2 | 1) >> 16, 0xFFFF)

    def test_stock_answer_refuses_a_headset_once_a_phone_is_bound(self):
        self.client()
        a = 0x200D7000
        self.uc.mem_write(a, b'\x01\x02\x03\x04\x05\x06')
        self.hook(0x0C119BA0, lambda: 0)
        for bound, phone, accept in (
            (0, b'\x09' * 6, 1), (1, b'\x09' * 6, 0), (1, b'\x01\x02\x03\x04\x05\x06', 1)
        ):
            self.sent.clear()
            self.uc.mem_write(0x2009CD42, phone)
            h = self.hook(0x0C1CE088, lambda b=bound: b)
            self.rust('forward_pair', a)
            self.uc.hook_del(h)
            (code, payload, _), = self.sent
            self.assertEqual((code, payload[6]), (92, accept))

    def test_search_result_layout(self):
        p, out = 0x200D8000, 0x200D8100
        self.uc.mem_write(
            p,
            b'\x01\x02\x03\x04\x05\x06' + b'AirPods Pro'.ljust(
                66, b'\0'
            ) + struct.pack('<Ib3x', 0x240418, -58)
        )
        n = self.rust('found', p, out)
        self.assertEqual(self.rd(out + 8, n), b'AirPods Pro')
        self.assertEqual((self.w(out), self.w(out + 4)), (0x240418, 0xFFFFFFC6))
        # the band's own printing routine for the same record must agree on the class and the signal strength
        seen = []
        self.hook(0x0C118EC0, lambda: seen.append((self.r(2), self.w(self.uc.reg_read(UC_ARM_REG_SP) + 4))))
        self.raw(0x0C4D6180, 0, p)
        self.assertEqual(seen, [(p + 6, 0xFFFFFFC6)])

    def test_the_lock_of_the_storage(self):
        """Taken and given back by the two functions of the firmware that every file operation of yaffs calls.
        One task waits for it meanwhile.
        """
        lock, task = 0x2008EAD4, 0x200D8000  # a running task
        self.assertEqual(
            (self.w(lock) & 0xFFFF, self.w(lock + 12)), (1, 0xFFFFFFFF), 'as the firmware starts'
        )
        self.uc.mem_write(task, bytes(0x200))
        self.w(task + 12, 7)
        self.uc.mem_write(task + 0x1C, b'\3')
        self.w(0x20093A80, task)
        self.assertEqual(self.rust('storage'), 1)
        self.raw(0x0C39C574)
        self.assertEqual((self.rust('storage'), self.w(lock + 12)), (0, 7))
        self.uc.mem_write(lock, struct.pack('<h', -1))
        self.assertEqual(self.rust('storage'), 0, 'with a task in the queue')
        self.uc.mem_write(lock, struct.pack('<h', 0))
        self.raw(0x0C39C584)
        self.assertEqual((self.rust('storage'), self.w(lock + 12)), (1, 0xFFFFFFFF))

    def test_the_own_priority(self):
        """The firmware's own code changes the running task's record, and nobody else's. The next task in the
        line is the idle one.
        """
        this, task, idle = 0x20093A80, 0x200D8000, 0x200D8400
        for t, number, now in ((task, 42, 103), (idle, 0, 0)):
            self.uc.mem_write(t, bytes(0x200))
            self.w(t + 12, number)
            self.uc.mem_write(t + 0x10, bytes([now, now]))
            self.uc.mem_write(t + 0x1C, b'\3')
        self.w(task, idle)
        self.w(idle + 4, task)
        self.w(this, task)
        for want, before in ((106, 103), (106, 106), (103, 106), (1, 103)):
            self.assertEqual(self.rust('priority', want), before)
            self.assertEqual(
                (self.rd(task + 0x10, 2), self.rd(idle + 0x10, 2)), (bytes([want, 103]), b'\0\0')
            )
            self.assertEqual(self.w(this), task)

    def test_the_packets_in_the_radio_chip(self):
        """The firmware's own code finds a link's record, hands packets to the chip and takes its reports. The
        module's count has to agree with it all the time.
        """
        none = 0xFFFFFFFF
        self.assertEqual(self.rust('in_radio', 0x81), none, 'before Bluetooth has started')
        program, state, chip, links, way = 0x200D8000, 0x200D8040, 0x200D8100, (
            0x200D8408, 0x200D8508, 0x200D8608
        ), CB
        self.w(0x200B7610, program)
        self.w(program, state)
        self.w(state + 0x10, 0)
        self.assertEqual(self.rust('in_radio', 0x81), none, 'without a link')
        for a in (chip, *links):
            self.uc.mem_write(a - 8, bytes(0xF8))
        self.w(state + 0x10, links[0])
        [self.w(a - 8, b) for a, b in zip(links, links[1:])]
        # the phone (LE), the headphones, a computer
        for a, number, kind in zip(links, (0x40, 0x81, 0x82), (0xC2, 1, 1)):
            self.w(a, chip)
            self.w(a + 8, number)
            self.uc.mem_write(a + 0xC, bytes([kind]))
        for a, number in zip(links, (0x40, 0x81, 0x82)):
            self.assertEqual(self.raw(0x0C3BBA44, chip, number), a)
        self.assertEqual([self.rust('in_radio', n) for n in (0x40, 0x81, 0x82, 0x83)], [none, 0, 0, none])
        taken = []
        self.w(chip, 0x5150)
        self.w(chip + 4, chip + 0xC0)
        self.w(chip + 0xC0 + 0xC, way | 1)
        self.hook(way, lambda: taken.append(self.r(2)) or 0)
        self.uc.mem_write(chip + 0x9C, struct.pack('<4H', 1021, 251, 1021, 0))
        self.uc.mem_write(chip + 0xA6, struct.pack('<4H', 3, 8, 8, 0))

        def hand_over(record):
            p = 0x200DA000
            self.uc.mem_write(p, struct.pack('<4HH', 620 + 12, 12, 0x81, 0x41, 2) + bytes(700))
            return self.raw(0x0C3B971A, chip, record, p, 0)

        for n in (1, 2, 3):
            self.assertEqual(hand_over(links[1]), 1)
            self.assertEqual((self.rust('in_radio', 0x81), self.rust('in_radio', 0x82)), (n, 0))
        self.assertEqual(hand_over(links[1]), 0, 'the chip has no room for a fourth')
        self.assertEqual((self.rust('in_radio', 0x81), taken), (3, [625] * 3))
        report = 0x200DB000
        for count, left in ((1, 2), (2, 0), (1, 0)):
            self.uc.mem_write(report, struct.pack('<BxHH', 1, 0x81, count))
            self.raw(0x0C3BBF8C, chip, report)
            self.assertEqual(self.rust('in_radio', 0x81), left)
        # records that lead nowhere or in a circle
        self.w(links[2] - 8, links[0])
        self.assertEqual(self.rust('in_radio', 0x83), none)
        for wild in (1, 0x0C0A0000, 0x40084000, 0x200D8409, 0x3FFFFFFC):
            self.w(state + 0x10, wild)
            self.assertEqual(self.rust('in_radio', 0x81), none)

    def test_the_store_for_pictures(self):
        """A heap that the firmware's own code has set up, and the function that hands out its memory."""
        self.assertEqual(self.rust('picture_memory'), 0, 'before the screen has started')
        a, record, cache, room, size = 0x200D8000, 0x200D8040, 0x200D8100, 0x20110000, 0x20000
        self.uc.mem_write(record, bytes(0x40))
        self.uc.mem_write(cache, bytes(0x40))
        self.uc.mem_write(room, bytes(size))
        task = 0x200D9000
        self.uc.mem_write(task, bytes(0x200))
        self.w(task + 12, 7)
        self.uc.mem_write(task + 0x1C, b'\3')
        self.w(0x20093A80, task)
        heap = self.raw(0x0C121A98, 0, room, size)
        self.assertEqual(heap, room)
        self.w(record + 8, heap)
        self.w(cache + 8, 0x600000)
        self.w(a, record)
        self.w(0x200A2508, a)
        self.w(0x200A2424, cache)
        free = self.rust('picture_memory')
        self.assertAlmostEqual(free, size - 0x178, delta=16)
        blocks = []
        for n in (37632, 32256, 1000):
            blocks.append(self.raw(0x0C2A1404, n))
            self.assertTrue(room < blocks[-1] < room + size)
            now = self.rust('picture_memory')
            self.assertAlmostEqual(free - now, n + 63, delta=24)
            free = now
        self.raw(0x0C2A13E8, blocks[1])
        self.assertAlmostEqual(self.rust('picture_memory') - free, 32256 + 63, delta=24)

    # --- the touch chip: the firmware's own bus driver (0x0c11f31c) with the registers of an imitated bus chip
    def touch_chip(self, driver=0x2009679C, number=3):
        """The driver's record and bus object as the firmware has them, the registers of bus 3, a clock that
        goes on with every look, and the system's timer.
        """
        u, self.record, self.bus, config = self.uc, 0x200D9000, 0x200D9400, 0x200D9500
        [u.mem_write(a, bytes(0x100)) for a in (self.record, self.bus, config)]
        self.w(driver, self.record)
        self.w(self.record + 0x44, self.bus)
        self.w(self.bus, 0x2C642D00)
        self.w(self.bus + 4, config)
        self.w(config + 8, 400000)
        self.w(self.bus + 0xC, 1)
        self.w(self.bus + 0x10, number)
        u.mem_write(0x200CF09C + 0x78 * 3, b'\1')  # open; the wake lock and the chip's own log
        u.mem_write(0x200CF45C + 3, b'\0')
        self.hook(0x0C555580, lambda: 0)
        self.hook(0x0C5555A8, lambda: 0)
        self.hook(0x0C4E1240, lambda: 0)
        self.answers, self.buffer, self.errors, self.now, self.alarm, self.asked, self.on_read, self.saved = b'', [], 0, 1000, None, [], None, None
        self.pace = 4

        def read(_, at, size, __):
            # nothing to send, room for more, bytes there
            if at == 0x70:
                return 6 | (8 if self.buffer else 0)
            if at == 0x78:
                return len(self.buffer)
            if at == 0x34:
                return self.errors
            if at == 0x04:
                return 0x5A
            # why it was refused: nobody answered to this address
            if at == 0x80:
                return 1 if self.errors & 0x40 else 0
            if at == 0x10:
                if self.buffer:
                    return self.buffer.pop(0)
                self.errors |= 1
            return 0

        def write(_, at, size, value, __):
            if at == 0x10:
                self.asked.append((value, self.priority(), self.level()))
                self.on_read and self.on_read()
                if value & 0x100 and self.answers:
                    self.buffer.append(self.answers[0])
                    self.answers = self.answers[1:]

        u.mmio_map(0x40061000, 0x1000, read, None, write, None)
        regs = [*range(UC_ARM_REG_R0, UC_ARM_REG_R0 + 13), UC_ARM_REG_SP, UC_ARM_REG_LR, UC_ARM_REG_XPSR]
        back = 0x1C2F0300
        u.mem_write(back, b'\xfe\xe7')

        def clock(uc, *_):
            self.now += self.pace
            # the timer's interrupt: everything as before afterwards
            if self.alarm and self.saved is None and self.now >= self.alarm[0] and self.level() == 0:
                _, run, arg = self.alarm
                self.alarm = None
                self.saved = [uc.reg_read(r) for r in regs]
                uc.reg_write(UC_ARM_REG_R0, arg)
                uc.reg_write(UC_ARM_REG_SP, uc.reg_read(UC_ARM_REG_SP) - 0x200)
                uc.reg_write(UC_ARM_REG_LR, back | 1)
                uc.reg_write(UC_ARM_REG_PC, run | 1)
                return
            uc.reg_write(UC_ARM_REG_R0, self.now)
            uc.reg_write(UC_ARM_REG_PC, uc.reg_read(UC_ARM_REG_LR) | 1)

        def ends(uc, *_):
            [uc.reg_write(r, v) for r, v in zip(regs, self.saved)]
            self.saved = None
            uc.reg_write(UC_ARM_REG_R0, self.now)
            uc.reg_write(UC_ARM_REG_PC, uc.reg_read(UC_ARM_REG_LR) | 1)

        u.hook_add(UC_HOOK_CODE, clock, None, 0x0C4E0E98, 0x0C4E0E98)
        u.hook_add(UC_HOOK_CODE, ends, None, back, back)

        def start():
            sp = u.reg_read(UC_ARM_REG_SP)
            self.assertEqual(self.r(3), 0)
            self.alarm = (self.now + self.r(2) * 16384 // 10000, self.w(sp), self.w(sp + 4))
            return 0

        self.hook(WD_START, start)
        self.task_with(104)
        self.pins = []
        u.mmio_map(
            0xE000E000,
            0x1000,
            lambda *_: 0,
            None,
            lambda _, at, size, value, __: self.pins.append((at, value, self.level())),
            None
        )

    def level(self):
        return self.uc.reg_read(UC_ARM_REG_BASEPRI)

    def task_with(self, priority):
        task, idle = 0x200D8000, 0x200D8400
        for t, number, now in ((task, 54, priority), (idle, 0, 0)):
            self.uc.mem_write(t, bytes(0x200))
            self.w(t + 12, number)
            self.uc.mem_write(t + 0x10, bytes([now, now]))
            self.uc.mem_write(t + 0x1C, b'\3')
        self.w(task, idle)
        self.w(idle + 4, task)
        self.w(0x20093A80, task)

    def priority(self):
        return self.rd(0x200D8010, 1)[0]

    def ask_the_chip(self, bytes_, flags=1):
        """One message, as the touch drivers send it, through the table that the bus object points to now."""
        self.LIMIT = 4000000
        message, to = 0x200D9600, 0x200D9700
        self.uc.mem_write(message, struct.pack('<IHHII', 400000, 0x5A, flags, to, bytes_))
        self.uc.mem_write(to, bytes(64))
        before = self.now
        result = self.raw(self.w(self.w(self.bus)) & ~1, self.bus, message, 1)
        return (
            result - (1 << 32) if result >> 31 else result
        ), self.rd(to, bytes_), (self.now - before) / 16.384

    def touches(self):
        self.rust('touch_report', 0x200D9800)
        self.assertEqual(self.w(0x200D9810), 1)
        return tuple(self.w(0x200D9800 + 4 * i) for i in range(3))

    def who(self):
        self.rust('touch_report', 0x200D9800)
        return chr(self.w(0x200D980C))

    def test_the_touch_guard_only_replaces_what_it_knows(self):
        self.assertEqual(self.rust('touch_guard'), 0, 'without a touch chip')
        self.rust('touch_report', 0x200D9800)
        self.assertEqual(self.w(0x200D9810), 0, 'and says so')
        self.touch_chip()
        own = 0x2C642D00
        self.w(self.bus, own + 0x10)
        self.assertEqual((self.rust('touch_guard'), self.w(self.bus)), (0, own + 0x10), 'another driver')
        self.w(self.bus, own)
        self.assertEqual(self.rust('touch_guard'), 1)
        table = self.w(self.bus)
        self.assertNotEqual(table, own)
        self.assertEqual([self.w(table + 8), self.w(table + 12)], [0, 0])
        self.assertEqual((self.rust('touch_guard'), self.w(self.bus)), (1, table), 'twice')
        self.setUp()
        self.touch_chip(driver=0x20096CDC)
        self.assertEqual(self.rust('touch_guard'), 1, 'the other touch driver')

    def test_who_asks_the_touch_chip_is_not_pushed_aside(self):
        self.touch_chip()
        self.answers = b'\x11\x22\x33'
        self.assertEqual(self.ask_the_chip(3)[:2], (0, b'\x11\x22\x33'), 'the firmware alone')
        self.assertEqual({p for _, p, _ in self.asked}, {104})
        self.rust('touch_guard')
        for task, meanwhile in ((104, 225), (90, 225), (224, 224)):
            self.task_with(task)
            self.asked.clear()
            self.answers = b'\x44\x55'
            result, got, took = self.ask_the_chip(2)
            self.assertEqual((result, got), (0, b'\x44\x55'))
            self.assertEqual(({p for _, p, _ in self.asked}, self.priority()), ({meanwhile}, task))
        self.asked.clear()
        self.assertEqual(self.ask_the_chip(2, flags=0)[0], 0, 'something written')
        self.assertEqual([v & 0x3FF for v, _, _ in self.asked], [0, 0x200])
        self.assertEqual(self.touches()[:2], (0, 0))

    def test_a_touch_that_comes_in_waits_for_its_turn_and_is_counted(self):
        self.touch_chip()
        self.rust('touch_guard')
        job = self.record + 0x58 + 0x18
        # not if one waited before, and not when "hpwork" itself asks
        for task, already, counted in ((104, 0, 1), (90, 0, 2), (104, 1, 2), (224, 0, 2)):
            self.task_with(task)
            self.w(job, 0x0C1068F1 if already else 0)
            self.on_read = lambda: self.w(job, 0x0C1068F1)
            self.answers = b'\1\2'
            self.assertEqual(self.ask_the_chip(2)[0], 0)
            self.assertEqual(self.touches()[0], counted, (task, already))
        self.on_read = None
        self.rust('touch_anew')
        self.assertEqual(self.touches(), (0, 0, 0))

    def test_an_answer_that_never_comes_costs_20_ms_and_not_a_second(self):
        self.touch_chip()
        self.task_with(224)
        result, _, took = self.ask_the_chip(2)
        self.assertEqual(result, -1)
        self.assertAlmostEqual(took, 977, delta=3, msg='the firmware alone')
        self.errors = 0
        self.rust('touch_guard')
        self.alarm = None
        result, _, took = self.ask_the_chip(2)
        self.assertEqual((result, self.priority()), (-1, 224))
        self.assertTrue(19 < took < 23, took)
        self.assertEqual(self.touches()[:2], (0, 1))
        self.assertTrue(20 <= self.touches()[2] <= 23)
        # each time it is asked again it gets twice the time; an answer brings the usual patience back, a
        # quick refusal changes nothing
        for n, most in enumerate((40, 80, 160, 320, 320), 2):
            self.errors = 0
            result, _, took = self.ask_the_chip(2)
            self.assertEqual(result, -1)
            self.assertTrue(most - 4 < took < most + 8, took)
            self.assertEqual(self.touches()[1], n)
        self.errors = 0x40
        self.on_read = lambda: setattr(self, 'errors', 0x40)
        result, _, took = self.ask_the_chip(2)
        self.assertEqual(result, -1)
        self.assertLess(took, 5)
        self.on_read = None
        self.errors = 0
        self.now += 9000
        _, _, took = self.ask_the_chip(2)
        self.assertTrue(316 < took < 328, took)
        self.assertEqual(self.touches()[1], 7)
        self.errors = 0
        self.answers = b'\7\7'
        self.assertEqual(self.ask_the_chip(2)[0], 0)
        self.errors = 0
        self.now += 3000
        result, _, took = self.ask_the_chip(2)
        self.assertEqual(result, -1)
        self.assertTrue(took < 26, took)
        self.assertEqual(self.touches()[1], 8)

    def test_a_chip_that_stays_mute_does_not_cost_the_music_anything(self):
        """The check every 5 seconds asks again and again, above everybody else. It never gets more than 40
        ms, and it does not use up the patience of the others.
        """
        self.touch_chip()
        self.rust('touch_guard')
        self.task_with(90)
        for most in (20, 40, 40, 40, 40):
            self.errors = 0
            self.now += 7000
            result, _, took = self.ask_the_chip(2)
            self.assertEqual(result, -1)
            self.assertTrue(most - 4 < took < most + 6, (most, took))
        self.assertEqual(self.who(), 'C')
        self.uc.reg_write(UC_ARM_REG_BASEPRI, 0x80)
        self.task_with(104)
        for most in (20, 40, 80):
            self.errors = 0
            self.now += 7000
            result, _, took = self.ask_the_chip(2)
            self.assertTrue(most - 4 < took < most + 6, (most, took))
        self.assertEqual(self.who(), 'S')
        self.uc.reg_write(UC_ARM_REG_BASEPRI, 0)
        self.task_with(224)
        self.errors = 0
        _, _, took = self.ask_the_chip(2)
        self.assertTrue(16 < took < 26, took)
        self.assertEqual(self.who(), 'T')

    def test_a_long_message_gets_the_time_it_needs(self):
        """A new program for the touch chip would come in pieces of a kilobyte, and each takes 23 ms at 400
        kHz.
        """
        for bytes_, extra in ((12, 0), (1024, 23), (4096, 92)):
            self.setUp()
            self.touch_chip()
            self.rust('touch_guard')
            self.ask_the_chip = lambda n, keep=self.ask_the_chip: keep(n)
            message = 0x200D9600
            self.LIMIT = 4000000
            self.uc.mem_write(message, struct.pack('<IHHII', 400000, 0x5A, 1, 0x3C6C0000, bytes_))
            before = self.now
            result = self.raw(self.w(self.w(self.bus)) & ~1, self.bus, message, 1)
            took = (self.now - before) / 16.384
            self.assertEqual(result, 0xFFFFFFFF)
            self.assertTrue(19 + extra < took < 26 + extra, (bytes_, took))

    def test_a_question_that_takes_no_time_is_not_taken_for_a_long_one(self):
        self.touch_chip()
        self.rust('touch_guard')
        self.answers = b'\1\2'
        self.ask_the_chip(2)
        self.rust('touch_anew')
        self.pace = 0
        for now in (5000, 5001):
            self.now = now
            self.answers = b'\3\4'
            result, got, took = self.ask_the_chip(2)
            self.assertEqual((result, got, took), (0, b'\3\4', 0))
            self.assertEqual(self.touches(), (0, 0, 0), 'over within one tick of the clock')

        # the alarm of an earlier question rings right at the beginning of this one
        def ring():
            self.alarm = (self.now, *self.alarm[1:]) if self.alarm and not self.rung else self.alarm
            self.rung = True

        for now in (6000, 6001):
            self.now = now
            self.rung = False
            self.on_read = ring
            self.answers = b'\5\6'
            result, got, _ = self.ask_the_chip(2)
            self.assertEqual((result, got, self.touches()), (0, b'\5\6', (0, 0, 0)), 'it still has its 20 ms')

    def test_the_display_waits_no_longer_either_although_it_holds_interrupts_back(self):
        """The power manager calls the touch driver in a critical section. The alarm has to ring there, but a
        touch still has to wait.
        """
        self.touch_chip()
        self.rust('touch_guard')
        job = self.record + 0x58 + 0x18
        off, on = (0x184, 1 << 12), (0x104, 1 << 12)
        hold = lambda n: self.uc.reg_write(UC_ARM_REG_BASEPRI, n)
        hold(0x80)
        self.answers = b'\1\2'
        result, got, _ = self.ask_the_chip(2)
        self.assertEqual((result, got, self.level(), self.priority()), (0, b'\1\2', 0x80, 104))
        self.assertEqual({(p, l) for _, p, l in self.asked}, {(225, 0)})
        self.assertEqual([x[:2] for x in self.pins], [off, on])
        self.assertEqual([x[2] for x in self.pins], [0x80, 0x80], 'switched while everything is held back')
        self.errors = 0
        self.pins.clear()
        result, _, took = self.ask_the_chip(2)
        self.assertEqual((result, self.level(), self.priority()), (-1, 0x80, 104))
        self.assertTrue(19 < took < 26, took)
        self.assertEqual([x[:2] for x in self.pins], [off, on])
        self.assertEqual((self.touches()[:2], self.who()), ((0, 1), 'S'))
        self.on_read = lambda: self.w(job, 1)
        self.errors = 0
        self.answers = b'\1\2'
        self.ask_the_chip(2)
        self.assertEqual(self.touches()[0], 0, 'that touch would have waited without the guard, too')
        self.on_read = None
        self.w(job, 0)
        hold(0)
        self.pins.clear()
        self.errors = 0
        self.answers = b'\1\2'
        self.ask_the_chip(2)
        self.assertEqual((self.pins, self.level()), ([], 0))
        for task, letter in ((224, 'T'), (90, 'C')):
            self.task_with(task)
            self.errors = 0
            self.answers = b'\1\2'
            self.ask_the_chip(2)
            self.errors = 0
            self.assertEqual(self.ask_the_chip(2)[0], -1)
            self.assertEqual(self.who(), letter)

    def test_file_calls_reach_the_driver_layer(self):
        self.hook(0x0C38F688, lambda: self.w(self.r(1), 0x200D9000) or 0)
        self.hook(0x0C392774, lambda: 0)
        got = []
        self.hook(0x0C38ECD4, lambda: got.append((self.r(0), self.r(1), self.w(self.r(2)))) or 7)
        self.assertEqual(self.rust('ioctl', 5, 0x305, 0x12345678), 7)
        self.assertEqual(got, [(0x200D9000, 0x305, 0x12345678)])

        def seek():
            self.uc.reg_write(UC_ARM_REG_R1, 0)
            got.append((self.r(0), self.r(2), self.r(3), self.w(self.uc.reg_read(UC_ARM_REG_SP))))
            return 4096

        self.hook(0x0C38F9E8, seek)
        self.assertEqual(self.rust('seek', 5, 4096), 4096)
        self.assertEqual(got[-1], (0x200D9000, 4096, 0, 0))


if __name__ == '__main__':
    unittest.main()
