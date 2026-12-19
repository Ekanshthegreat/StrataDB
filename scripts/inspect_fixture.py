"""Write a deterministic v1 WAL to stdout for comparing inspect memory use."""
import struct
import sys
import zlib


def crc(data):
    return struct.pack("<I", zlib.crc32(data))


def write_history(output, count):
    key = b"AAPL"
    for sequence in range(1, count + 1):
        value = struct.pack("<Q", sequence)
        header = struct.pack("<4sBBHQII", b"STWL", 1, 1, 0, sequence, len(key), len(value))
        frame = header + crc(header) + key + value
        output.write(frame + crc(frame))


if __name__ == "__main__":
    write_history(sys.stdout.buffer, 500_000)
