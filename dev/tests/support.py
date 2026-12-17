"""Shared helpers: small local servers, a pass/fail counter, and test dictionaries."""
import http.server
import struct
import sys
import threading
import zlib
from functools import partial
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


class Results:
    def __init__(self):
        self.failures = 0

    def check(self, name, ok):
        print(("PASS " if ok else "FAIL ") + name)
        self.failures += not ok

    def finish(self):
        print(f"{self.failures} failure(s)")
        sys.exit(1 if self.failures else 0)


class Quiet(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *args):
        pass


def serve(handler, port):
    server = http.server.ThreadingHTTPServer(("127.0.0.1", port), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{port}/"


def serve_folder(folder, port):
    return serve(partial(Quiet, directory=str(folder)), port)


def png():
    """A valid 1x1 PNG."""
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 1, 1, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(b"\0\xff\0\0\xff")) + chunk(b"IEND", b""))


def mdict(entries, resource=False, title=""):
    """Writes a small MDict 2.0 archive: an .mdx when resource is False, an .mdd otherwise."""
    def block(data):
        return b"\2\0\0\0" + struct.pack(">I", zlib.adler32(data)) + zlib.compress(data)

    encoding, end = ("utf-16-le", b"\0\0") if resource else ("utf-8", b"\0")
    tag = "Library_Data" if resource else "Dictionary"
    header = (f'<{tag} GeneratedByEngineVersion="2.0" RequiredEngineVersion="2.0" Encrypted="0" '
              f'Encoding="{"" if resource else "UTF-8"}" Format="Html" Title="{title}"/>\r\n\0').encode("utf-16-le")
    records, keys = b"", b""
    for key, value in entries:
        keys += struct.pack(">Q", len(records)) + key.encode(encoding) + end
        records += value if resource else value + b"\0"
    key_block = block(keys)
    text = lambda key: struct.pack(">H", len(key)) + key.encode(encoding) + end
    info = (struct.pack(">Q", len(entries)) + text(entries[0][0]) + text(entries[-1][0])
            + struct.pack(">QQ", len(key_block), len(keys)))
    info_block = block(info)
    sizes = struct.pack(">QQQQQ", 1, len(entries), len(info), len(info_block), len(key_block))
    record_block = block(records)
    return (struct.pack(">I", len(header)) + header + struct.pack("<I", zlib.adler32(header))
            + sizes + struct.pack(">I", zlib.adler32(sizes)) + info_block + key_block
            + struct.pack(">QQQQ", 1, len(entries), 16, len(record_block))
            + struct.pack(">QQ", len(record_block), len(records)) + record_block)
