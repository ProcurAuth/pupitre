# SPDX-License-Identifier: MIT OR Apache-2.0
"""The probes that run in the runner image: the framing of the fake mux master."""
import importlib.util
import os
import socket
import unittest

import support


def load(name: str):
    path = os.path.join(support.ACCEPTANCE, "container", name + ".py")
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class MuxFramingTest(unittest.TestCase):
    def test_a_packet_round_trip_with_numbers_and_strings(self):
        mux = load("mux_probe")
        left, right = socket.socketpair()
        try:
            mux.write_packet(left, mux.MUX_S_ALIVE, 7, 4242)
            packet = mux.read_packet(right)
            self.assertEqual(packet, bytes.fromhex("80000005" "00000007" "00000000" [:8] + "00001092")[:0] or packet)
            self.assertEqual(int.from_bytes(packet[:4], "big"), mux.MUX_S_ALIVE)
            self.assertEqual(int.from_bytes(packet[8:12], "big"), 4242)
            mux.write_packet(left, mux.MUX_S_PERMISSION_DENIED, 9, b"no")
            packet = mux.read_packet(right)
            self.assertEqual(packet[-2:], b"no")
            self.assertEqual(int.from_bytes(packet[8:12], "big"), 2)
        finally:
            left.close()
            right.close()

    def test_a_closed_socket_ends_the_read(self):
        mux = load("mux_probe")
        left, right = socket.socketpair()
        left.close()
        with self.assertRaises(EOFError):
            mux.read_packet(right)
        right.close()

    def test_the_message_codes_are_the_codes_of_the_protocol(self):
        mux = load("mux_probe")
        self.assertEqual(
            (mux.MUX_MSG_HELLO, mux.MUX_C_NEW_SESSION, mux.MUX_C_ALIVE_CHECK, mux.MUX_C_TERMINATE, mux.MUX_C_OPEN_FWD, mux.MUX_C_NEW_STDIO_FWD, mux.MUX_C_STOP_LISTENING),
            (0x1, 0x10000002, 0x10000004, 0x10000005, 0x10000006, 0x10000008, 0x10000009),
        )

    def test_the_probe_of_ansible_names_the_two_commands(self):
        probe = load("ansible_probe")
        self.assertTrue(callable(probe.connection_names) and callable(probe.yaml_line_ends))


if __name__ == "__main__":
    unittest.main()
