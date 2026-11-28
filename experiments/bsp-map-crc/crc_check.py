# SPDX-License-Identifier: GPL-3.0-or-later
# Independent check with zlib (standard CRC-32): same lumps, same order.
import struct, sys, zlib
with open(sys.argv[1], "rb") as f:
    data = f.read()
version, *lumps = struct.unpack_from("<i30i", data, 0)
crc = 0
for i in range(1, 15):
    ofs, ln = lumps[2 * i], lumps[2 * i + 1]
    crc = zlib.crc32(data[ofs:ofs + ln], crc)
print(f"version={version} standard_crc32={crc} engine_value={crc ^ 0xFFFFFFFF}")
