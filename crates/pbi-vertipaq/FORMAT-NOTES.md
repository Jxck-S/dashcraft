# pbi-vertipaq — format notes

Notes on the on-disk formats handled (or about to be handled) by this crate. Sources
and licences: see `REFERENCES.md`. Observations marked *(sample)* come from the
`DataModel` of `reference/samples/microsoft/Revenue Opportunities.pbix` (Microsoft
Power BI Desktop sample, MIT; compatibility level 1606), unless another committed sample
is named; the tests in `tests/` assert them. *(observed)* marks behaviour seen in Power
BI Desktop files that the committed samples do not show.

## 1. PBIX `DataModel` container

The `DataModel` ZIP entry is normally *stored* (not deflated). All integers are
little-endian.

### 1.1 Signature (offset 0, 102 bytes)

| Bytes | Meaning |
|---|---|
| UTF-16LE `This backup was created using XPress9 compression.` + `00 00` | single-threaded XPress9 |
| UTF-16LE `This backup was created using multithreaded XPrs9.` + `00 00` | multi-threaded XPress9 |
| `FF FE` + UTF-16LE `STREAM_STORAGE_SIGNATURE_)!@#$%^&*(` (72 bytes) | **uncompressed** ABF (the stream *is* the backup) |

Both XPress9 texts are 50 UTF-16 code units, so text + NUL = 102 bytes. The decoder
matches the text at offset 0 and ignores the two NUL bytes. A raw `.abf` file and
`xl/model/item.data` in Power Pivot workbooks use the same three variants.

### 1.2 Chunks

```
chunk := u32 uncompressed_size, u32 compressed_size, u8[compressed_size] payload
```

The payload is one (in practice exactly one) or more whole XPress9 blocks; the decoded
size must equal `uncompressed_size`. A `(0, 0)` chunk is legal and empty.

*Single-threaded*: chunks follow the signature until end of stream. **All chunks form a
single XPress9 session**: block indices continue (0, 1, 2, ...) and back-references may
reach into earlier chunks (one reference-decoder instance is reused for the whole
stream).

*Multi-threaded*: after the signature comes a 40-byte header

| Offset | Type | Field |
|---|---|---|
| 102 | u64 | main chunks per thread |
| 110 | u64 | prefix chunks per thread |
| 118 | u64 | prefix thread count |
| 126 | u64 | main thread count |
| 134 | u64 | nominal chunk uncompressed size (informational) |

followed by `prefix_thread_count` groups of `prefix_chunks_per_thread` chunks, then
`main_thread_count` groups of `main_chunks_per_thread` chunks. **Each group is an
independent XPress9 session** (block index restarts at 0, no shared history), so groups
can be decoded in parallel; output order = stream order (prefix groups, then main
groups). Field order and group order follow pbixray; we have **no real multi-threaded
sample yet** — the layout is covered only by synthetic tests.

*(sample)* single-threaded, exactly **one chunk**: 1,572,864 bytes uncompressed from
210,588 bytes (210,698-byte stream). The other committed samples are single-threaded too.

## 2. XPress9 block

```
u32 magic            0x4E86D72A
u32 orig_size        decoded bytes of this block
u32 encoded_bits     total block size in BITS, including the 256 header bits
u32 flags            see below
u32 reserved         must be 0 (also the CRC seed)
u32 session          session signature, constant within a session
u32 block_index      0, 1, 2, ... within a session
u32 header_crc       CRC-32C (Castagnoli, reflected 0x82F63B78) of the first 28 bytes
bits                 ceil(encoded_bits / 8) - 32 bytes of LSB-first bit stream
```

`flags`: bits 0–12 table size in bits (MTF state + both code-length tables);
13–15 `log2(window) - 16` (window 64 KiB … 8 MiB); 16–17 MTF entries / 2 (0, 2, 4);
18 pointer min match − 3; 19 MTF min match − 2; 20–31 must be zero. All blocks of a
session must have identical window / MTF / min-match parameters.

*(sample)* flags `0x0006CB24`: table 2,852 bits, window 2^22 (4 MiB), 4 MTF entries,
pointer min match 4, MTF min match 2; encoded 1,684,704 bits. The MIT encoder in the
`xpress9` PyPI package produces the same MTF/min-match parameters (window 2^16 for
small inputs).

### 2.1 Bit stream

Bits are consumed LSB-first (bit *k* = bit *k mod 8* of byte *k / 8*); multi-bit fields
are little-endian. Huffman codewords are written most-significant bit first.

1. **MTF state** (only if MTF entries > 0): 1 bit "previous token was a match"; then per
   entry 5 bits `m` (must be < window log2) and `m` bits `v`; offset = `v + 2^m`.
2. **Code lengths** for the *short* alphabet (704 = 256 literals + 28 offset slots × 16
   lengths), then for the *long-length* alphabet (256). Each table starts with 3 bits:
   * `0` = stored: with `M = floor(log2(n))`, the first `2^(M+1) - n` symbols get `M`
     bits, the rest `M+1` (704 → 320×9 + 384×10; 256 → all 8).
   * `1` = meta-coded: 33 meta-code lengths (1 bit "same as previous", else 3 bits value,
     where values ≥ previous are incremented; start previous = 4; max 8), then meta
     symbols until the table is full (start previous = 8): `0..=27` literal length;
     `28` zeros up to the next multiple of 16; `29` zero run of `5 + 2 bits` (if the
     2 bits are 3: add 3-bit values while they equal 7) that must stay inside the
     current 16-symbol row; `30` repeat previous non-zero length; `31` length of the
     symbol 16 positions earlier (non-zero); `32` that length + 1 (≤ 27).
   * Other values are invalid.
   The consumed bits must equal the table size in `flags`.
3. **Codes**: canonical (DEFLATE ordering: by length, then symbol), max 27 bits, and the
   code must be complete (Kraft sum = 1) unless it has exactly one symbol, which then
   costs its declared length (1..=15) per use. *(observed)* short codes up to 17 bits,
   long-length codes up to 13 bits.
4. **Symbols** until `orig_size` bytes are produced:
   * `< 256`: literal.
   * else `c = sym - 256`, `slot = c >> 4`, `len = c & 15`; if `len == 15`:
     `L` = long-length symbol; if `L ≥ 232`: `L = read(L-232) + 2^(L-232) + 231`;
     `len = L + 15`.
   * `slot < mtf_entries`: MTF match, `len += mtf_min`; index = `slot + (previous
     token was a match)` (must be < entries); offset = entry[index], moved to front.
   * otherwise explicit offset: `len += ptr_min`; `n = slot - mtf_entries`;
     offset = `read(n) + 2^n`; pushed to the front of the MTF list (last entry drops).
   * Offsets must be ≤ the window size and ≤ the session history; matches may overlap
     their source and must not run past `orig_size`.
5. Afterwards the consumed bits must equal `encoded_bits` exactly.

## 3. Decoder design (this crate)

* `decompress_datamodel(bytes, &Limits)` → ABF bytes; `DataModelDecoder<R: Read>`
  streams chunk by chunk (also implements `Read`); `Xpress9Decoder` is a reusable
  session decoder; `decompress_block` decodes a standalone session-opening chunk;
  `fuzz_decompress` never panics; `detect_format` sniffs the signature.
* `Limits` (default): total output 4 GiB, per-chunk declared uncompressed and compressed
  size 2 GiB − 1 (the reference implementation uses `int` sizes). Sizes are checked
  *before* decoding; output memory grows only with bytes actually produced
  (`try_reserve`, no zero-fill), compressed chunk buffers grow with bytes actually read,
  and history is trimmed to the window (memory ≈ window + chunk in streaming mode).
* Every corrupt input maps to an `Xpress9Error`; chunk-level errors are wrapped in
  `InChunk { chunk, offset, .. }` (`innermost()` strips the context).
* Performance *(sample, Apple Silicon, release)*: ~1.4 ms for 1.6 MB (~1.1 GB/s, single
  run in `tests/xpress9_fixture.rs`); the downloaded AdventureWorks sample, 8.4 MB →
  22.9 MB, ~40 ms. Debug build ~7 ms for the sample.
* Not yet done: parallel decoding of multi-threaded groups (they are independent, so
  `std::thread::scope` over pre-scanned group boundaries is straightforward).

### 3.1 Encoder and `DataModel` writer

Ported from BIcraft (see `REFERENCES.md` #15, #16), a structural port of Microsoft's C
encoder; the bit stream and every choice that affects it are unchanged.

* `Xpress9Encoder::new(max_window_log2)` (16..=22; about 9 × 2^window bytes of state, 36 MiB at 2^22),
  `start_session(&EncoderParams, seed)`, optional `prime(history)` (only directly after
  `start_session`; the last window/2 bytes become history), then `compress(input, flush)`
  returns whole blocks. Without `flush` the encoder may keep data buffered; a flushed call
  ends its last block, so each flushed call decodes to exactly its input. Block indices and
  the session signature (`CRC-32C` of the seed's eight little-endian bytes; upstream uses
  `__rdtsc()`) carry across calls. Any error ends the session. `compress(input, &params)` is
  the one-shot form with `DEFAULT_SESSION_SEED`.
* `EncoderParams` mirrors `XPRESS9_ENCODER_PARAMS` plus `Xpress9Flag_UseSSE2`
  (`sse2_hash_insert`, reproduced with scalar code; it hashes 32-bit lanes and changes which
  matches are found, not the format). `power_bi_desktop()` is window 2^22, 4 MTF entries,
  lookup depth 3, optimization level 1 (lazy evaluation), minimum lengths 4/2, SSE2
  insertion: re-encoding the committed Microsoft samples' ABF with it in `Exact` mode at
  their chunk size gives Desktop's bytes exactly, apart from the session signature and the
  header CRC (`tests/xpress9_fixture.rs`).
* A block ends when the intermediate buffer (twice the data buffer) fills, so
  incompressible input gives blocks of about a window, compressible input fewer, larger
  blocks; the window shifts within a block.
* Hardening beyond upstream: the MTF minimum-length test (`CHECK_MTF` and its lookahead
  variants) reads `_pComp[1..min]` without checking `pEndData`. When a match runs to the
  end of the loaded data and the next pass starts in the last byte or two (one more byte of
  input, or a window shift), upstream compares stale buffer bytes and can emit an MTF match
  longer than the remaining input, which does not decode to the input (for example
  65 537 zero bytes at window 2^16). The port rejects such a match; wherever upstream's
  output is valid the bytes are the same (all 30 C vectors still match).
* `compress_datamodel(abf, &FramingPlan)` writes the single-threaded layout of §1 with the
  `SINGLE_THREADED_SIGNATURE` banner: chunks of `chunk_size` (1 byte..=2 MiB, default
  2 MiB; Desktop refuses larger single-threaded chunks), each flushed, all in one session.
  The session seed is derived from the content (FNV-1a of the length and the first and last
  64 KiB, mixed with their CRC-32C), so the output is deterministic. Modes:
  `Exact` is one sequential session (the C encoder's output; Desktop's for its preset);
  `Balanced` compresses each chunk in its own session primed with the preceding 256 KiB
  (`PARALLEL_HISTORY`), then renumbers the blocks into one session and recomputes the
  header CRCs; `Fast` (default) is `Balanced` with the lookup depth clamped to 1.
  `threads` (0 = available parallelism, at most 8) never changes the output: workers take
  chunk indices from a counter and results are stored by index, and the lowest-index error
  is reported. The multi-threaded layout is read but not written.
* Throughput *(release, Windows x64, 6-core desktop CPU, 8 MiB synthetic inputs, single
  run of the ignored `throughput` test in `tests/xpress9_encoder.rs`)*: Desktop preset
  30–60 MB/s on one core (`Exact`); `Balanced` 35–63 MB/s on one thread and 99–157 MB/s
  with 8; `Fast` 43–76 MB/s on one thread and 135–180 MB/s with 8, for a compressed size
  0–12 % larger than `Exact`. Decoding the same output: 290–1 300 MB/s.

## 4. ABF backup container (`src/abf/`)

Sources: [MS-XLDM] §2.1 (page layout, `BackupLogHeaderType`, CRC end markers), pbixray
`abf/*.py` (structure of header, directory and log; join on `StoragePath`), and the
samples. *(sample)* = 1,572,864 bytes, SHA-256
`192622713e64c5ed70a9be3bb24a06e207e41c13411f24fc43340c1477c31dbd` (the same as
Microsoft's XPress9 library produces through pbixray's `xpress9` binding).

### 4.1 Layout

All sections are page aligned (page = 4096 bytes) and zero-padded.

| Offset | Content |
|---|---|
| 0 | `FF FE` + UTF-16LE `STREAM_STORAGE_SIGNATURE_)!@#$%^&*(` (72 bytes) |
| 72 | **Backup header**: UTF-16LE XML `<BackupLog>`, NUL-padded to 4096. We decode up to the first U+0000. |
| `m_cbOffsetData` (4096) | **Files section**: stored files back to back, in virtual-directory order: `ADDITIONAL_LOG`, `PARTITIONS`, the model files, and last the `LOG` |
| `m_cbOffsetHeader` | **Virtual directory**: UTF-8 XML `<VirtualDirectory>`, `DataSize` bytes, then zero padding |

*(sample)* header: `BackupRestoreSyncVersion` 140, `Fault` false, `faultcode` 0,
`ErrorCode` false, `EncryptionFlag` false, `EncryptionKey` 0, `ApplyCompression` false,
`m_cbOffsetHeader` 1,445,888, `DataSize` 125,788, `Files` 453, `ObjectID` (GUID),
`m_cbOffsetData` 4096. `ADDITIONAL_LOG` (112 bytes at 4096) and `PARTITIONS` (28 bytes)
precede the first model file at 4236 — files are **not** individually page aligned.

Header flags ([MS-XLDM] says Power Pivot files MUST set `ErrorCode` and
`ApplyCompression` to true; Power BI writes both false):

* `ErrorCode` = true: every stored entry (including `LOG`) ends with a 4-byte CRC marker
  (MSB-first CRC-32, polynomial `0x04C11DB7`, init `0xFFFFFFFF`, per [MS-XLDM]
  §2.1.2.2.1.1). The virtual-directory `Size` includes it; we strip it
  (`AbfFile::size = stored_size - 4`) and do **not** verify it (no Power BI sample has it).
* `ApplyCompression` = true: stored files are individually compressed ("Xpress", XPress8
  in pbixray); the log `Size` is then the uncompressed size. Decoded by `src/xpress8.rs`
  (§4.4): `AbfArchive::read_file` decompresses (and `metadata`/`vertipaq` read through it);
  `AbfArchive::read` stays zero-copy and returns `AbfError::CompressedFile`; `read_stored`
  gives the raw chunks.
* `EncryptionFlag` = true: rejected (`AbfError::Encrypted`).

### 4.2 Virtual directory

`<VirtualDirectory>` → `<BackupFile>`: `Path` (storage name), `Size`, `m_cbOffsetHeader`
(absolute offset), `Delete`, `CreatedTimestamp`, `Access`, `LastWriteTime` (FILETIME
ticks). Storage names are 20 upper-case hex digits, except `ADDITIONAL_LOG`, `PARTITIONS`
and `LOG`. *(sample)* 453 entries = 2 + 450 model files + `LOG` (397,370 bytes at
1,047,450, the last entry). Every entry's range is bounds-checked at parse time.

### 4.3 Backup log (`LOG` entry)

UTF-16LE with BOM `FF FE`, XML `<BackupLog>`: `BackupRestoreSyncVersion` (`11.53`),
`ServerRoot`, `SvrEncryptPwdFlag`, `ServerEnableBinaryXML`, `ServerEnableCompression`,
`CompressionFlag`, `EncryptionFlag`, `ObjectName`/`ObjectId` (database GUID), `Write`,
`OlapInfo`, `IsTabular`, `Collations/Collation`, `Languages/Language` (LCID 1033), and
`FileGroups/FileGroup` with `Class`, `ID`, `Name`, `ObjectVersion`, `PersistLocation`,
`PersistLocationPath`, `StorageLocationPath`, `ObjectID`, `FileList/BackupFile` (`Path`
= original absolute server path, `StoragePath` = storage name, `LastWriteTime`, `Size`).

*(sample)* two file groups: class 100002 (database: `<db>.<n>.db.xml` next to the
database folder and `<db>.<n>.db\<n>.CryptKey.bin`) and class 100069 (448 model files
under `<db>.<n>.db\`). Log `Size` equals directory `Size` for all 450 files.

**Logical paths** (`AbfFile::logical_path`): the original path relative to the longest
matching `PersistLocationPath`/`StorageLocationPath`/`ServerRoot` (case-insensitive),
`\` → `/`, empty/`.`/`..` segments dropped; other absolute paths keep only the file
name. So `metadata.sqlitedb`, `1.CryptKey.bin`, `<db>.1.db.xml` and
`<Table> (<id>).tbl/<partition id>.prt/<n>.<Table> (<id>).<Column> (<id>).0.idf`. The
absolute paths contain the workstation user profile and are never stored, logged or put
in error messages. Lookups (`find`, `read`) are case-insensitive and accept `\`.

Storage folder and file names are sanitised by the engine: `-` in object names becomes a
space (`RowNumber-2662979B-…` → `RowNumber 2662979B …`), and a table keeps the folder
name it was created with (*(sample)* `Calculations` lives in `Fact (2595).tbl` and
`Sales stage` in `SalesStage (2450).tbl`), so always resolve files through
`metadata.sqlitedb` (§5), never by building names from table/column names.

*(sample)* extensions: 189 `.idf`, 189 `.idfmeta`, 36 `.dictionary`, 33 `.hidx`, 1
`.sqlitedb` (712,704 bytes), 1 `.xml`, 1 `.bin`.

Verification: the 450 file names and sizes are identical to pbixray 0.15.5's
`file_log` (pbixray keeps the absolute path for the `.db.xml`, which names the author's
workspace folder; we make it relative).

### 4.4 Per-file compression (`ApplyCompression`, `src/xpress8.rs`)

Sources: [MS-XCA] §2.3/§2.4 (Plain LZ77, the authoritative algorithm), the chunk framing
of `xpress8-python` `decompress_chunked` and pbixray `utils.get_data_slice`, and a
cross-check of Microsoft's ESE `_xpress` decoder (`xdecode.c`/`xdecode.i`, compiled with
`CODING_ALG=1` = `CODING_DIRECT2`, vendored MIT in `xpress8-python`). See `REFERENCES.md`.

A compressed file (after the CRC marker is stripped) is a sequence of chunks:

| Bytes | Field |
|---|---|
| u16 LE | uncompressed size `U` (≤ 65,535) |
| u16 LE | compressed size `C` |
| `C` | payload: stored verbatim if `C == U`, else one Plain LZ77 block of `U` bytes |

Chunks are independent (each block's matches reach only into its own output). `C > U` is
invalid. The concatenation must equal the backup-log `Size`.

Plain LZ77 block: 32-bit LE flag words, consumed MSB first (bit 31 first), one flag per
token; `0` = literal byte, `1` = match: u16 LE `v`, offset = `(v >> 3) + 1` (≤ 8,192),
length code = `v & 7`; code 7 continues in a nibble that alternates between the low
nibble of a fresh byte and the high nibble of that same byte at the next long match;
nibble 15 continues in a byte, byte 255 in a u16 (0 → u32) holding the full length − 3
(must be ≥ 22); the length is the sum + 3. Matches may overlap. The reference decoder
stops when the declared output size is reached (a final match is truncated); we do the
same and report every other inconsistency (`Xpress8Error`).

*(verified locally, not committed)* the two Power Pivot workbooks in pbixray's `data/`
(`null_data_id.xlsx`, `Supplier Quality Analysis Sample-no-PV.xlsx`): header
`ErrorCode` and `ApplyCompression` true, 34 and 206 files, every file decompresses to its
log size. `ADDITIONAL_LOG`, `PARTITIONS`, `LOG` and the virtual directory are not
compressed.

### 4.5 Writer (`src/abf/writer.rs`, `src/abf/fresh.rs`)

Ported from BIcraft (provenance headers in the files). The writer produces the
uncompressed ABF stream. The XPress9 encoder and `DataModel` framing (`src/xpress9/`) turn
that stream into a PBIX `DataModel`.

**`AbfWriter`** (`AbfArchive::to_writer`, `AbfWriter::new`) re-packs a parsed backup.

- `replace(path, bytes)` swaps a file's content. The path is resolved as `find` resolves
  it, but a path that matches several files is `AmbiguousPath`.
- `replace_metadata_sqlitedb(bytes)` replaces `metadata.sqlitedb`.
- `remove(path)` drops a file. Removing an added file cancels the addition.
- `add(path, bytes)` stores a new file. `path` is relative to the database folder.
  - Refused (`Unsupported`): empty or absolute paths, `.`/`..` segments, `:` and control
    characters.
  - An existing path (ASCII case-insensitive) is `PathExists`.
- `finish()` lays the stream out and parses it back (`verify`). Before it returns, it
  checks the file count and that every added file reads back at its path with its size.

The three XML documents are **patched, not re-serialized**:

| Document | What changes |
|---|---|
| Header `BackupLog` (UTF-16LE at byte 72) | `m_cbOffsetHeader`, `DataSize` and `Files`. `m_cbOffsetData` is always 4096. |
| Files-section `BackupLog` | `Size` of replaced files. Records of removed files are cut out; records of added files are inserted. |
| `VirtualDirectory` | `Size` and `m_cbOffsetHeader` of every entry. Entries are cut out or inserted. |

- Only an element whose value changes is rewritten. Every other byte (order, unknown
  elements, server paths, timestamps, escaping) is kept, and an unchanged document is
  copied verbatim.
- A document is re-encoded in the encoding and BOM it was read in. If decoding and
  re-encoding does not reproduce its bytes, the document is still copied when unchanged,
  but patching it is `Unsupported`.

Layout written (as Desktop's):

1. The header page, copied when unchanged.
2. The files back to back from offset 4096, in the original directory order, with no gaps.
3. Zero padding to a page.
4. The virtual directory. `DataSize` is its length, without padding.
5. Zero padding to a page, which ends the stream.

*(samples)* All three committed samples re-pack **byte-identically** with no edit, with each
file replaced by its own bytes, and after a replace followed by replacing back. A
non-canonical input (gaps, non-zero padding, a short last page) is normalized. Sizes and
offsets use checked arithmetic (`Write` on overflow).

**Added files.** An added file's directory entry, stream position and backup-log record go
just before `metadata.sqlitedb`, in the order added. That is the order the engine lists a
database's files, `metadata.sqlitedb` last before `LOG`. If there is no `metadata.sqlitedb`,
they go before `LOG`, at the end of the last file group.

- The backup-log path is the group's `PersistLocationPath` + `\` + the logical path, with `\`
  separators.
- The directory timestamps are copied from the `metadata.sqlitedb` entry. The backup-log
  `LastWriteTime` is the largest one in the group.
- **Storage names** are 20 upper-case hex digits. Digit 13 is `4` and digit 17 is `8`–`B`,
  the shape of the first 80 bits of a version-4 GUID, as Desktop's are. They are derived from
  the logical path (FNV-1a + SplitMix64), salted until unused (ASCII case-insensitive).

Adding and removing are container operations only. The caller writes the matching
`StorageFolder`/`StorageFile` rows of `metadata.sqlitedb` (§5).

**Refused edits** (`Unsupported`):

- replacing or removing `LOG`: the writer generates the backup log;
- any edit of a backup with CRC end markers (`ErrorCode`): the marker format is unconfirmed;
- any edit of a backup with per-file compression (`ApplyCompression`, §4.4): there is no
  XPress8 encoder.

An unedited CRC or `ApplyCompression` backup still copies through. Error messages never
contain the absolute server paths of the log.

**Timestamps are kept.** Replaced files keep their directory and backup-log times, and
added files copy theirs, so the output depends only on the input and the edits. No clock is
read. A restore does not check these times.

**`new_backup(&NewBackup)`** writes the backup of a brand-new database, laid out as the
engine writes the image of a database it has just created:

1. The header page.
2. `ADDITIONAL_LOG`: BOM + UTF-16LE `<Property><ProductName>Default</ProductName></Property>`.
3. `PARTITIONS`: BOM + UTF-16LE `<Partitions/>`.
4. `<id>.<version>.db.xml`, in file group `Class` 100002 (`PersistLocation` 0, the
   database's `ObjectVersion` and `ObjectID`).
5. Optionally `<id>.0.db\0.CryptKey.bin`, in the same group.
6. `<id>.0.db\metadata.sqlitedb`, in file group `Class` 100069 (`ObjectVersion` and
   `PersistLocation` −1, the zero GUID).
7. `LOG`.
8. The virtual directory, in UTF-8.

- The files-section log says `BackupRestoreSyncVersion` 11.53, `IsTabular` true, no
  compression, no encryption, and one `Language` (the LCID).
- The header says `BackupRestoreSyncVersion` 140, `ErrorCode`, `EncryptionFlag` and
  `ApplyCompression` false, and the caller's `ObjectID`.
- Every time field is the caller's `file_time`.
- Ids must be ASCII letters, digits, `-` and `_`. A server root containing control
  characters is refused.
- The result is checked by parsing it and reading `metadata.sqlitedb` back.
- Column and system-table files are then added with `AbfWriter::add`.

**`database_key(seed)`** writes `0.CryptKey.bin` (144 bytes, `DATABASE_KEY_LEN`), which
Desktop requires on a new database:

1. A 16-byte identifier, identical in every engine-written key.
2. Eight `u32` fields: 4, 48, 80, 16, 1, 7, −1, 0.
3. A CryptoAPI `SIMPLEBLOB` header: `CALG_3DES` session key, `CALG_RSA_KEYX` exchange
   algorithm.
4. The 64-byte PKCS #1 v1.5 block, little-endian, holding the key in the clear: the 24-byte
   key with odd parity, a zero, non-zero padding, `02 00`.
5. Four zero bytes and the identifier again.

The key and the padding come from `seed`.

**Deviations from Desktop** (by design; none affects a restore):

- `DEFAULT_SERVER_ROOT` is `\\?\C:\DashCraft\Data`, not the author's workspace folder. The
  engine restores into its own folder, and only paths relative to the database folder matter.
- Storage names are hashed, not random.
- Timestamps come from the input or from `file_time`, never from the clock.
- The database key is derived from a seed rather than drawn at random.

Whether Power BI Desktop opens a `DataModel` built from these pieces is checked by the
integration stage (`pbi-pbix`, `convert.pbix`), not here.

## 5. `metadata.sqlitedb` (`src/metadata/`)

SQLite 3 database (*(sample)* `DBPROPERTIES.SCHEMAVERSION` = 123, 70 tables). Opened
in memory with `sqlite3_deserialize` (read-only, `SQLITE_DBCONFIG_DEFENSIVE`, untrusted
schema, triggers and views disabled, `query_only`). Tables are read with `SELECT *` and
columns looked up by name (column names come from `PRAGMA table_info`, because
rusqlite's `column_names()` panics on non-UTF-8 names in a corrupt schema).

### 5.1 TOM tables → `pbi_model::Model`

The tables mirror the TOM / `TMSCHEMA_*` rowsets: `Model`, `Table`, `Column`, `Measure`,
`Partition`, `Relationship`, `Expression`, `QueryGroup`, `Hierarchy`, `Level`,
`Annotation` (`ObjectType`, `ObjectID`), `Role`, `TablePermission`, `ColumnPermission`, `Culture`,
`LinguisticMetadata`, `Perspective`, `PerspectiveTable` (`PerspectiveID`, `TableID`,
`IncludeAll`), `PerspectiveColumn` / `PerspectiveMeasure` / `PerspectiveHierarchy`
(`PerspectiveTableID` and `ColumnID` / `MeasureID` / `HierarchyID`; members of another table are
dropped), `Variation`, `CalculationGroup`, `CalculationItem`,
`FormatStringDefinition`, `DetailRowsDefinition`, `KPI`, `DataSource`, ... Codes are the
TOM enumeration values (verified against the Learn API reference):

| Field | Codes |
|---|---|
| `Column.ExplicitDataType` / `InferredDataType` / `Measure.DataType` | 1 Automatic, 2 String, 6 Int64, 8 Double, 9 DateTime, 10 Decimal, 11 Boolean, 17 Binary, 19 Unknown, 20 Variant. Effective type = explicit unless Automatic, then inferred. |
| `Column.Type` (legacy `BindingType`) | 1 Data, 2 Calculated, 3 RowNumber, 4 CalculatedTableColumn (name only in `InferredName`) |
| `Partition.Type` | 1 Query, 2 Calculated, 3 None (internal tables), 4 M, 5 Entity, 6 PolicyRange, 7 CalculationGroup, 8 Inferred; text in `QueryDefinition` |
| `Partition.Mode` / `Model.DefaultMode` | 0 Import, 1 DirectQuery, 2 Default, 3 Push, 4 Dual, 5 DirectLake |
| `Partition.DataView` | 0 Full, 1 Sample, 3 Default |
| `Relationship.From/ToCardinality` (legacy `FromEnd…`) | 1 One, 2 Many |
| `CrossFilteringBehavior` | 1 OneDirection, 2 BothDirections, 3 Automatic |
| `SecurityFilteringBehavior` | 1 OneDirection, 2 BothDirections, 3 None |
| `JoinOnDateBehavior` | 1 DateAndTime, 2 DatePartOnly |
| `SummarizeBy` | 1 Default, 2 None, 3 Sum, 4 Min, 5 Max, 6 Count, 7 Average, 8 DistinctCount |
| `Expression.Kind` | 0 M, 1 DAX |
| `Model.DefaultPowerBIDataSourceVersion` | 0 PowerBI_V1, 1 PowerBI_V2, 2 PowerBI_V3 |
| `Annotation.ObjectType` | 1 Model, 3 Table, 4 Column, 6 Partition, 7 Relationship, 8 Measure, 9 Hierarchy, 10 Level, 13 Culture, 29 Perspective, 34 Role, 36 TablePermission, 41 Expression, 51 QueryGroup |
| `Table.SystemFlags` | bit 0 = internal storage table (`H$` attribute hierarchy, `R$` relationship index, `U$` user hierarchy); 2 = calculated table (incl. auto date tables) |

*(sample)* 84 `Table` rows: 8 with `SystemFlags` 0, 1 with 2 (the calculated
`Calendar`), 75 internal (69 `H$`, 6 `R$`). The model therefore has 9 TOM tables, 6
measures, 1 calculated column, 8 M partitions and 1 calculated-table partition, and 6
single-direction many-to-one relationships from the fact table `Calculations`.
`Expression` and `QueryGroup` are empty. The `.db.xml` gives the database name (GUID)
and `CompatibilityLevel` 1606. The tables with `__PBI_LocalDateTable` /
`__PBI_TemplateDateTable` annotations and the `joinOnDateBehavior: datePartOnly`
relationship of the auto date/time feature are covered by the synthetic metadata tests.

Verification: table names, kinds, column and measure counts, measure names and
relationship counts of all committed samples (and the downloaded AdventureWorks sample,
which has calculation groups) match `reference/samples/microsoft/expected.json`, which
was cross-checked with pbixray (`tests/abf_fixture.rs`).

### 5.2 Storage tables → `StorageMap`

```text
Table ─TableStorageID→ TableStorage ─StorageFolderID→ StorageFolder.Path  ("T (12).tbl")
Partition ─PartitionStorageID→ PartitionStorage (StoragePosition, StorageFolderID "T (12).tbl\15.prt")
    PartitionStorage ─SegmentMapStorageID→ SegmentMapStorage (RecordCount, SegmentCount, RecordsPerSegment)
Column ─ColumnStorageID→ ColumnStorage (StoragePosition, Statistics_*, DictionaryStorageID)
    ColumnStorage ←ColumnStorageID─ ColumnPartitionStorage (one per partition)
        ─StorageFileID→ StorageFile (.idf)
        ─SegmentStorageID→ SegmentStorage (SegmentCount) ─StorageFileID→ StorageFile (.idfmeta)
    ColumnStorage ─DictionaryStorageID→ DictionaryStorage ─StorageFileID→ StorageFile (.dictionary)
Column ─AttributeHierarchyID→ AttributeHierarchy → AttributeHierarchyStorage
        ─StorageFileID→ StorageFile (.hidx), SystemTableID → H$ table
StorageFile = (StorageFolderID → StorageFolder.Path) + "\" + FileName  = logical path
```

`StorageFile.OwnerType` *(sample)*: 22 dictionary, 23 idf, 24 idfmeta, 27 hidx;
`StorageFolder.OwnerType` 18 table folder, 20 partition folder. A `StorageFileID` of 0
means "no file".

`DictionaryStorage` *(sample)*:

| `Type` | `DataType` | Meaning | Rows |
|---|---|---|---|
| 0 | 19 | no dictionary (`H$` and row-number columns) | 111 |
| 1 | 2 | hash dictionary of strings (`DictionaryFlags` 3), `BaseId` 2 | 18 |
| 1 | 6 | hash dictionary of integers, `IsOperatingOn32` = 1 | 14 |
| 1 | 8 | hash dictionary of doubles (DateTime columns: dates are stored as doubles) | 4 |
| 2 | 6 | value encoding: no file, `BaseId` (e.g. −3, −2, 31, 41637), `Magnitude` 1.0 or 0.0001 | 39 |
| 2 | 8 | value encoding of doubles, `BaseId` −2, 41637, 42002, `Magnitude` 1.0 or 10.0 | 3 |

Hash-encoded columns whose only value is BLANK (`Statistics_DistinctStates` = 1) have
**no** dictionary file (`StorageFileID` 0) — *(sample)* one in `Regional Sales
Sample.pbix` (`Opportunities[Blank]`).

`ColumnStorage.Statistics_*`: `DistinctStates` (cardinality), `MinDataID`/`MaxDataID`
(*(sample)* data ids start at 3 for hash dictionaries), `RowCount`, `HasNulls`,
`RLERuns`, `DBType` (OLE DB: 130 WSTR, 20 I8, 7 DATE, 6 CY, 5 R8), `XMType` (0 int, 1
real, 2 string), `CompressionType`. `AttributeHierarchyStorage.MinValue`/`MaxValue` hold data
values and are **not** copied into the map.

*(sample)* every partition has exactly one segment; `SegmentMapStorage.RecordCount` is
the table's row count (e.g. `Opportunity` 486, the calculated `Calendar` 1,096). For the
69 data, calculated and calculated-table columns of the 9 TOM tables every referenced
file exists in the archive, and their decoded values match pbixray's (§7.7).

### 5.3 Legacy XML metadata (compatibility level 1100/1103, `src/metadata/xml.rs`)

Power Pivot workbooks (and SSAS 2012/2014 tabular backups) have no `metadata.sqlitedb`.
Each object is an ASSL `Load` document (`ParentObject` + `ObjectDefinition`, default
namespace `http://schemas.microsoft.com/analysisservices/2003/engine`, newer elements in
`ddl200`/`ddl200_200`/`ddl300`/`ddl300_300` namespaces; matched by local name):

| File | Read |
|---|---|
| `<db>.<n>.db.xml` | `Database/Name`, `CompatibilityLevel` (§5, `database.rs`) |
| `Model.<n>.cub.xml` | `Cube/Name`; `Dimensions/Dimension` (`DimensionID`, `Name`, `Visible`) = tables in order |
| `<dimension id>.<n>.dim.xml` | `Dimension/Description`, `Annotations`; `Attributes/Attribute` (`ID`, `Name`, `Type`, `KeyColumns/KeyColumn/DataType` + `Source` `ColumnBinding`/`ExpressionBinding`/`RowNumberBinding`, `AttributeHierarchyVisible`, `AttributeHierarchyDisplayFolder`, `FormatString`, `OrderBy`/`OrderByAttributeID`); `Hierarchies/Hierarchy/Levels/Level/SourceAttributeID`; `Relationships/Relationship` (`ID`, `Visible`, `From`/`ToRelationshipEnd` with `Multiplicity`, `DimensionID`, `Attributes/Attribute/AttributeID`) |
| `MdxScript.<n>.scr.xml` | `Commands/Command/Text` with `CREATE MEASURE 'T'[M]=<DAX>;` (annotations `Table`, `FullName`) |
| `<id>.<n>.prt.xml` | `ParentObject/MeasureGroupID` (= dimension ID) + `Partition/Name` + `Source` `QueryBinding` (`DataSourceID`, `QueryDefinition`) |
| `<id>.<n>.ds.xml` | `DataSource/ID`, `Name` only (connection strings are never read) |

Key data types: `WChar` → string, `BigInt`/`Integer`/… → int64, `Double` → double,
`Currency` → decimal, `Date` → dateTime, `Boolean`, `Binary`, `Empty` (calculated columns)
→ automatic. `ColumnID`s are XML-encoded (`Plant_x0020_ID` → `Plant ID`).

Each backup-log file group has its own root, so the logical paths of the cube's
measure groups and partitions are relative to *their* folders (several `info.<n>.xml`
share a path); files are therefore found by suffix and attached through `ParentObject`.

*(verified locally)* `Supplier Quality Analysis Sample-no-PV.xlsx`: 8 tables, 29 columns
(2 calculated), 11 measures, 7 relationships, compatibility level 1103 — the same schema
pbixray 0.15.5 reports.

**Storage (`<dim id>.<n>.tbl.xml`):** an `XMSimpleTable` `XMObject` tree (`class`
attribute, `Properties`, `Members/Member{Name, XMObject}`, `Collections/Collection{Name,
XMObject*}`, `DataObjects/DataObject/XMObject`):

* `Members/SegmentMap` (`XMMultiPartSegmentMap`) → `Partitions` (`XMSegment1Map`,
  `Records`) = rows per partition;
* `Collections/Columns` → one `XMRawColumn` per attribute (`name` = attribute ID, e.g.
  `CalculatedColumn1 1`), with `Members/ColumnStats` (`DistinctStates`, `MinDataID`, …),
  `Collections/Segments` → `XMColumnSegment` (`Records`; `Members/CompressionInfo` with
  the class `XMHybridRLECompressionInfo<class XMRENoSplitCompressionInfo<n>>` (members
  `RLECompression` = `BookmarkBits`, `StorageAllocSize`, `StorageUsedSize`,
  `SegmentNeedsResizing`, and `SubCompression`), `XMRENoSplitCompressionInfo<n>` or
  `XM123CompressionInfo`; `SubSegment` (`Records`); `ColumnSegmentStats` = the `SS`
  fields of `.idfmeta`), and `DataObjects`: `XMHashDataDictionary<XM_String|XM_Long|XM_Real>`
  (`name` = the `.dictionary` file; `LastId`, `Nullable`, `Unique`, `DictionaryFlags`)
  or `XMValueDataDictionary<XM_Long|XM_Real>` (`BaseId`, `Magnitude`), and one
  `XMRawColumnPartitionDataObject` per partition (`name` = the `.idf` file,
  `SegmentCount`).

These are exactly the `.idfmeta` fields (§7.1) in XML form; the loader builds the
`ColumnPartitionMeta` inline (`ColumnPartitionFiles::meta`, compression class names mapped
to the `.idfmeta` class codes) and resolves file names with `AbfArchive::find_file_name`
(the `.dim` folder is its own file group). The `.idf` and `.dictionary` files have the
same layout as in Power BI, so the regular decoder applies unchanged. Calculated columns
(key type `Empty`) get their type from the dictionary class. Internal `H$`/`R$` tables
are not mapped.

*(verified locally, not committed)* both sample workbooks decode without a diagnostic;
the 5 tables of the Supplier Quality sample for which pbixray ships reference CSVs
(`Category`, `Defect Type`, `Material Type`, `Metrics` (6,145 rows), `Plant`) are
identical row for row (as multisets; `Metrics` is in storage order).

### 5.4 metadata.sqlitedb writer (`src/metadata/write/`)

The inverse of §5.1/§5.2, ported from BIcraft (MIT OR Apache-2.0; provenance header on every
file). The model input is the TMSL `model` object (what `model.bim` holds under `model`, or the
whole database object), so the writer needs no `pbi-model` → TMSL step of its own; nested objects
are read from their TMSL shape. The diff base is the base database mapped back to the same JSON
(`read_tmsl`), and writing that back changes nothing (the original bytes are returned).

| Entry point | Does |
|---|---|
| `fresh(_at)(model)` | a new database with the model-level part only (see "Fresh database") |
| `fresh_with_data(_at)(model, data)` | `fresh`, then `structural` on the result: the fresh-PBIX path |
| `apply(_at)(base, model)` | metadata-only edits (see "Writing") |
| `structural(_at)`, `structural_renamed_at(base, renames, model, data)` | adds, removes and renames tables, columns and relationships, with storage rows and a `StoragePlan` of ABF files to add and remove (see "Structural writing") |
| `read_tmsl`, `read_tables` | the diff base as TMSL JSON; every table as plain rows |

The `_at` variants take the clock (FILETIME ticks) that goes into every time column and commit
marker and seeds generated lineage tags, so their output is deterministic. A model without
`name` gets `Model` (TOM's default) in a fresh database and keeps the base's name in an edit.

#### Writing

- **SQLite.** The base bytes are deserialized into an in-memory `rusqlite` connection with the
  reader's hardening (§5: defensive, untrusted schema, no triggers or views, `cell_size_check`)
  and the reader's caps (`MetadataDb::MAX_SIZE`, `MAX_CELLS` per table). Only the rows that
  changed are written: gone rows are deleted, changed and new ones inserted or replaced by
  rowid (`ID` is the `INTEGER PRIMARY KEY` of every TMSCHEMA table; `DBPROPERTIES` rows keep
  their own rowids, matched by `NAME`). Every other row, the schema text and the pragmas stay
  as they were; there is no `VACUUM`.
  The result is serialized, read back and compared with the intended model; a mismatch is
  `Invalid`.
- **Matching.** Tables, roles and expressions by name; columns within their table; measures
  model-wide (a measure found in another table is a move). ASCII case-insensitive.
  Annotations by name, n-th occurrence to n-th occurrence.
- **IDs** are global: new rows take the next IDs above `max(MAXID, every loaded ID)` and
  `DBPROPERTIES.MAXID` follows. Duplicate IDs in the base, or running out, are `Invalid`.
- **Times.** A changed row gets `ModifiedTime` = now; a new row or a structural change also
  `StructureModifiedTime`. Only columns the row already has are written.
- **Commit markers.** `LASTCOMMITTED` and `LASTMETADATACHANGEFORSYNCCOMMITTED` move forward to
  the clock, never back, so no row is newer than the last commit; `LASTCUBEDATACHANGE` moves
  too when a structural write adds data. `LASTCUBESCHEMACHANGE` and the `Model` row's times are
  left alone.
- **New rows** take the columns of the table's existing rows; unknown columns get the value
  every existing row shares, else NULL. A changed measure expression or RLS filter resets
  `State` to 1 and `ErrorMessage` to NULL.
- **Removing** an object removes the rows keyed to it by (`ObjectType`, `ObjectID`):
  `Annotation`, `ExtendedProperty`, `ChangedProperty`, `ObjectTranslation`,
  `ExcludedArtifact`; a role also loses its permissions and members.
- **Refusals.** Every difference the writer cannot write is collected and returned together as
  `MetadataWriteError::UnsupportedChange` (`what`, `object`); nothing is written then.
  `apply` refuses whatever needs new column data: tables, columns and relationships added,
  removed or renamed, a column's `dataType`, `expression` or `sourceColumn`, partition changes,
  the model's `culture`.

#### Fresh database

- Page size 4096, UTF-8, `auto_vacuum` 0, rollback journal (header bytes 18–19 = 1, no WAL),
  `user_version` 0. `DBPROPERTIES` (`NAME` primary key) and then the 68 TMSCHEMA tables of
  `SCHEMAVERSION` 123 (Desktop 2.158) are created in the engine's order with the engine's
  `CREATE TABLE` text (`fresh.rs`, `SCHEMA`), so `sqlite_master` holds 69 tables plus the
  `DBPROPERTIES` autoindex.
- `DBPROPERTIES`: `MAXID`, `SCHEMAVERSION` and `LASTSCHEMAVERSION` 123,
  `DATABASEBLOCKINGSTATE` 0, `RESTOREABFSOURCE` 0, `LASTCUBEDATACHANGE`,
  `LASTCUBESCHEMACHANGE`, `DATASOURCEVERSION` (the model's `defaultPowerBIDataSourceVersion`
  code), `LASTCOMMITTED`, `LASTMETADATACHANGEFORSYNCCOMMITTED`,
  `LASTPBIPUBLICXMLACOMMITTEDTIME` 0, at the rowids the engine uses (they shift with
  `DATASOURCEVERSION`).
- Rows: the `Model` row (ID 1; every scalar property with TOM's default when absent:
  `DataSourceDefaultMaxConnections` 10, `DisableAutoExists` and `MaxParallelismPerRefresh` −1,
  `DataAccessOptions` as JSON indented by two spaces), the query groups and the shared
  expressions, with their annotations. Everything else (tables, cultures, perspectives, roles,
  model annotations that name tables) is added by the structural writer, so a model built from
  scratch and an edited one share every row writer. Model properties that name objects which do
  not exist yet (`defaultMeasure`, an expression's `parameterValuesColumn`) are refused.

#### Nested objects

Every object TMSL nests (hierarchies and levels, perspectives and their members, cultures with
translations and linguistic metadata, calculation groups, items and expressions, KPIs, detail
rows and format string definitions, refresh policies, variations, related column details,
calendars, query groups, data sources, functions, annotations, extended and changed properties,
role members and column permissions) is described once in `spec.rs`: its table, how its rows hang
off the owner (a foreign key, an owner pointer, or `ObjectType`/`ObjectID`), which column holds
which TMSL key with which conversion, and its children. `nested.rs` reads rows into JSON and
writes JSON differences into row edits from that one description.

- Items are matched by their key (`name`, `memberName`, `column`, …) or by position; a renamed
  item is removed and added again. Unmatched old items go with their subtree and dependents.
- Text is omitted when NULL or empty, flags and codes at their default; references are stored
  as IDs and read back as names (of the owner's table, or `{table, column}` pairs).
- Refused: an unmapped property, a wrong type, an unknown code, a reference to an object the
  model does not have; adding or removing hierarchies, levels and calculation items, and
  renaming or reordering them (their content is stored data: the `U$` tables and the
  calculation group table's rows); adding a calculation group outside a structural add; adding
  a data source (it needs an encrypted credential); changes under partitions.

#### Structural writing

`structural` runs two passes. Pass 1 diffs the model against the base by name, validates every
structural difference (refusals are collected first), removes relationships, columns and tables,
then adds tables, columns and relationships. Pass 2 is the metadata writer above on the result,
so every other difference is written the same way as by `apply`. Self-checks: no reference that
resolved in the base dangles, every removed file is gone from `StorageFile`, every added file
has a row, and the database reads back as the written model.

Storage rows follow the ownership graph of §5.2 in both directions (`Column.ColumnStorageID` and
`ColumnStorage.ColumnID`, `StorageFile.OwnerID` and the owner's `StorageFileID`, …). A new table
gets `TableStorage`, its `.tbl` folder, a partition with `PartitionStorage`,
`SegmentMapStorage` and a `.prt` folder, a row-number column, and for every column
`ColumnStorage`, `DictionaryStorage`, `ColumnPartitionStorage` and `SegmentStorage` per partition,
an `AttributeHierarchy` with its storage, and an `H$` system table (a full table: `SystemFlags`
1, `ModelID` 0, a `Type` 3 partition, `POS_TO_ID`/`ID_TO_POS` columns). A relationship gets
`RelationshipStorage` and `RelationshipIndexStorage` with its `R$` table; a user hierarchy its
`HierarchyStorage` and `U$` table. The data structs can also express the form the engine
writes for a table without rows (no dictionary file, no `H$` table, `MaterializationType` 2);
the encoder adapter picks it.

Names (*(observed)*; IDs make them unique):

| Item | Pattern |
|---|---|
| storage name of a user object | every character that is not a letter, digit or space becomes a space, then ` (<ID>)` |
| system tables | `H$<table>$<column>`, `R$<from table>$<relationship>`, `U$<table>$<hierarchy>` (storage names) |
| folders | `<table>.tbl`, system tables `<table>$(<table ID>).tbl`, partitions `<table folder>\<partition ID>.prt` |
| files | `<v>.<table>.<column>.<k>.idf` and `.idfmeta` (partition folder, `k` the partition position, `v` 1 for user and 0 for system columns), `1.<table>.<column>.dictionary` and `1.H$<table>$<column>.hidx` (table folder) |

The encoded content comes in plain structs (`EncodedData`: per table its partitions, row
counts, segment map, per column the storage position, statistics, dictionary and file sizes,
the attribute hierarchy and its `H$` table; per relationship the `R$` index; per user hierarchy
its `U$` table), independent of the VertiPaq encoder's types. The `StoragePlan` lists the ABF
logical paths to remove and the files to add (path and bytes), exactly what an ABF writer
takes.

- Removing an object deletes its whole storage subtree, system tables included, and its rows
  keyed by `ObjectType`/`ObjectID`; its files go to `plan.remove`. A removed column renumbers
  the remaining storage positions; a removed table takes its measures, hierarchies,
  permissions, perspective members and calculation group.
- `structural_renamed_at` first renames tables and columns in the base rows (names only;
  storage names and files stay, so the plan is empty), then diffs.
- Refused: removing the row-number column, a calculated-table column or a column or table that
  something kept still uses; adding a table, column, hierarchy or relationship without encoded
  data or with data that does not match (row counts, partitions, attribute hierarchy);
  relationship cardinalities other than many-to-one, one-to-one and many-to-many; partition
  sources other than `calculated`, `m`, `query` and `calculationGroup`; calculation items added,
  removed or renamed (the caller replaces the table instead).

*Verification:* the writer's tests (`src/metadata/write/tests/`) include fixtures that
Analysis Services wrote (`tests/data/metadata_engine/`, see its README): for each request, the
rows the writer produces equal the engine's. `tests/metadata_write.rs` writes a synthetic model
(every column type, measures with a KPI and a dynamic format string, calculated column and
table, relationship, hierarchy, perspective, culture, role with RLS, calculation group,
annotations, a parameter expression) from scratch and reads it back with the reader of §5.1/§5.2,
edits it, removes and renames objects, and checks refusals. A fuzz smoke test mutates the
fixture images and the model rows.

*Deviations from Desktop:* contents (rows, `CREATE` text, pragmas, `DBPROPERTIES`) match the
engine's; the SQLite page layout, freelist and header counters do not (an edit keeps the base's
pages and rowids and does not vacuum). Columns of new rows the writer has no value for are NULL.
Whether Desktop opens the result is checked by the later `pbi-pbix` stage.

## 6. Notes for the VertiPaq column decoder (`m3-vertipaq`)

Pre-implementation notes from `m3-abf`, kept for history. The implemented and verified
behaviour is in §7 (which supersedes the points below where they differ: BLANK is data
id 2 and dictionaries start at data id 3, not at the segment `min_data_id`).

Per column (`StorageMap` → `ColumnStorage`), for each `partitions[i]` in storage order:

1. `archive.read(idfmeta)` → per-segment metadata (pbixray `idfmeta.ksy`, CC0): tagged
   `<1:CP` / `<1:CS` / `<1:SS` / `<1:SDOs` blocks with segment record count, `min_data_id`,
   `has_nulls`, `bit_width`, the compression class (`0xABA5A` hybrid RLE with a
   bit-packed sub-segment, `0xABA37…0xABA56` fixed 1–32-bit packing, `0xABA57` general,
   `0xABA5B` "123") and the sub-segment record count.
2. `archive.read(idf)` → segments (`idf.ksy`): per segment a u64 primary-segment entry
   count, then (u32 data value, u32 repeat) RLE pairs, where data value + offset
   `0xFFFFFFFF` means "take the next `repeat` values from the bit-packed sub-segment";
   then a u64 sub-segment size in 8-byte words and the words (`64 / bit_width` values per
   word, add `min_data_id`). Cap the decoded rows at the segment's record count (pbixray
   notes garbage padding in some writers) and at `ColumnPartitionFiles::record_count`.
3. Data ids → values via `dictionary`:
   * `DictionaryEncoding::Value`: `value = (data_id + base_id) / magnitude` (integers;
     `magnitude` 1.0 for most columns; see §7.3).
   * `DictionaryEncoding::Hash` with a path: `archive.read(dictionary_path)`
     (`dictionary.ksy`, which follows [MS-XLDM] §2.3 column dictionaries): a leading
     `dictionary_type` (−1 invalid, 0 long, 1 real, 2 string — same values as
     `Statistics_XMType`); string dictionaries are pages of NUL-separated UTF-16LE strings,
     optionally Huffman-compressed (xmhuffman, MIT) and addressed by (u32 offset, u32
     page) record handles; numeric dictionaries are vectors of 4- or 8-byte elements
     (`is_operating_on_32` ⇒ 4). pbixray numbers dictionary entries from the segment
     `min_data_id`.
   * Hash without a path: every row is BLANK.
4. Logical type conversions (`ColumnStorage::data_type`): DateTime is stored as an OLE
   automation date (double days since 1899-12-30); Decimal (currency) as int64 × 10⁴;
   Boolean as int; String via the dictionary. Data id 0/1 handling for BLANK/null:
   check `Statistics_HasNulls` and `DictionaryStorage::is_nullable`.
5. `.hidx` (hash index, `AttributeHierarchyStorage::path`) is not needed to read values;
   sort order lives in the `H$` table given by `system_table_id`
   (`column_position_to_data` / `column_data_to_position` name its columns).
6. Row count of a table = `TableStorage::row_count`; skip `!has_values()` columns
   (row-number) and tables with `is_internal`.
7. `AbfArchive` is `Clone + Send + Sync` (shared `Arc`), so columns can be decoded in
   parallel with zero-copy `&[u8]` slices.

## 7. VertiPaq column decoding (`src/vertipaq/`)

Sources: [MS-XLDM] §2.3 (column data storage, dictionaries) and §2.7 (XMRENoSplit,
XMHybridRLE, Huffman), pbixray `vertipaq_decoder.py` + `idfmeta.ksy` / `idf.ksy` /
`dictionary.ksy`, xmhuffman `xmhuffman_kernel.c` (bit order), and the samples. All
integers little-endian.

### 7.1 `.idfmeta` (per column partition)

```text
"<1:CP\0" u64 segment_count  CS × n  "CP:1>\0"  ["<1:SDOs\0" CSDOs × n "SDOs:1>\0"]
CS   "<1:CS\0" u64 records u64 base_id u32 class u32 sub_class
     [class 0xABA5A: u64 bookmark_bits u64 alloc u64 used u8 needs_resizing]
     u32 first_run_value  SS  u8 has_subsegment  [subsegment CS: tag u64 records
     u64 base_id u8 0 "CS:1>\0"]  "CS:1>\0"
SS   "<1:SS\0" u64 distinct u32 min_data_id u32 max_data_id u32 original_min i64
     rle_sort_order u64 row_count u8 has_nulls u64 rle_runs u64 others "SS:1>\0"
```

Classes: `0xABA36 + n` = `XMRENoSplit<n>` (n = 1..10, 12, 16, 21, 32 defined; any
1..=32 accepted), `0xABA5A` hybrid RLE (inner class in `sub_class`), `0xABA57` general,
`0xABA5B` XM123 (row-number column only). `CS.records` is the authoritative row count;
the sum over segments must equal the partition's `SegmentMapStorage.RecordCount`
(checked). The `base_id` fields are not the bit-packing base (observed 0/1).
*(sample)* every user column has one hybrid segment (`0xABA5A`) with sub classes
`0xABA37`–`0xABA3F` (1–9 bits), `0xABA42` (12 bits) or `0xABA56` (32 bits), and an SDOs
block.

### 7.2 `.idf`

Per segment, in `.idfmeta` order: hybrid = `u64 n` + `n × (u32 value, u32 repeat)`
(primary/RLE segment) + `u64 m` + `m × u64` (bit-packed subsegment); plain
`XMRENoSplit` = `u64 m` + `m × u64` (spec-derived; no sample uses it). A primary entry with
`value + k == 0xFFFF_FFFF` — `k` = bit-packed values consumed so far in the segment,
i.e. the spec's negative 1-based offset — takes its `repeat` rows from the subsegment;
any other entry is an RLE run. Runs are capped at `records` (trailing slots are zeroed
allocation padding; some writers leave stale values) and must cover exactly `records`.
Words hold `64 / bit_width` values, low bits first (no value spans two words); a value
is `word bits + base`, where **base = 2 if the segment `has_nulls`, else
`SS.min_data_id`** (`min_data_id` excludes NULL). A subsegment of one zero word with
more packed rows than it can hold means "every value equals the base" (observed by
pbixray). A typical primary segment is `[(v, n), (0xFFFF_FFFF − k, m), …, (0, 0)…]`:
RLE runs and bit-packed stretches, padded with zero slots.

### 7.3 Data ids

* **2 = NULL / BLANK** (`XM_DATA_ID_NULL`), always; ids 0 and 1 never occur (invalid).
* Hash encoding: dictionary entry `i` has id `3 + i`, shared by all partitions (not
  derived from any segment's `min_data_id`). Ids past the dictionary are invalid.
* Value encoding (`DictionaryStorage.Type` 2, no file): `value = (id + BaseId) /
  Magnitude`; magnitude 1 keeps integers exact, other finite non-zero magnitudes give a
  double. *(sample)* `BaseId` −2, 31, 41637, 42002 (DateTime as days), `Magnitude` 1,
  0.0001 (an integer column stored in ten-thousandths) and 10.
* Hash encoding without a dictionary file: every row BLANK (*(sample)*
  `Opportunities[Blank]` of `Regional Sales Sample.pbix`, all ids 2; pbixray also yields
  all-null).
* Invalid ids (or values that cannot be converted, e.g. NaN to Int64): error by default
  (`InvalidIdPolicy::Error`), or BLANK + `VPQ002` warning (`InvalidIdPolicy::Blank`).

### 7.4 `.dictionary`

`i32 type` (0 long, 1 real, 2 string, −1 invalid) + 6 × `i32` hash info, then:

* long/real: `u64 count`, `u32 element_size` (long 4 or 8 → widened to i64; real 8;
  other sizes rejected), values. Trailing zero padding is ignored.
* string: `i64 string_count`, `i8 any_compressed`, `i64 longest`, `i64 page_count`
  (≤ 524,288), pages, then the record-handle vector `u64 count`, `u32 8`,
  `count × (u32 offset, u32 page)`. Page: `u64 mask` (1 = compressed), `u8
  contains_nulls`, `u64 start_index`, `u64 string_count`, `u8 compressed`,
  `DD CC BB AA`, store, `CD AB CD AB`.
  * Uncompressed store: `u64 remaining_chars`, `u64 used_chars`, `u64 allocation_bytes`,
    UTF-16LE buffer; the first `used_chars` units are NUL-terminated strings (the rest
    is slack). *(observed)* handle offsets of uncompressed pages count UTF-16 units
    (spec: bytes), so we split at NULs instead of trusting them.
  * Compressed store: `u32 total_bits`, `u32 mode` (703121 single charset, 703122
    multi), `u64 allocation`, `[u8 charset_byte]` (single only), `u32 decode_bits`
    (lookup hint, unused), 128-byte `encode_array` (4-bit code lengths, symbol `2i` in
    the low nibble of byte `i`), `u64 buffer_size`, buffer (`allocation` bytes).
    Canonical Huffman over bytes (lengths ≤ 15; over-subscribed codes rejected,
    incomplete codes accepted until an unused codeword is hit). Bit stream = 16-bit
    little-endian words read MSB first (swap each byte pair, read MSB first; a final odd
    byte is not swapped). String `k` of a page spans `[offset_k, offset_{k+1})` of the
    page's handles in handle order, the last ends at `total_bits`. Single charset: code
    unit = `charset_byte << 8 | symbol`; multi: symbols are UTF-16LE bytes (odd tail
    dropped). Invalid UTF-16 → U+FFFD.
  * Handle `k` = dictionary entry `k`; its string is the next unused string of its page.
* *(sample)* 36 dictionaries, all string pages uncompressed; `Regional Sales
  Sample.pbix` has one single-charset compressed page (charset byte 0) and the downloaded
  AdventureWorks sample seven. The multi-charset mode is covered by synthetic tests.
  Empty strings are distinct from BLANK (*(observed)* e.g. a one-entry `""` dictionary
  with NULL rows).

### 7.5 Types (`ColumnStorage::data_type` → Arrow, as `pbi-engine`)

| Logical | Arrow | Conversion |
|---|---|---|
| String | `Utf8` | dictionary text; numbers formatted |
| Int64 | `Int64` | integer; reals rounded |
| Double | `Float64` | as is |
| Decimal | `Decimal128(19, 4)` | stored integer = value × 10⁴ is the raw decimal |
| DateTime | `Timestamp(Microsecond, None)` | OLE days since 1899-12-30: whole days × 86 400 000 000 + round(fraction × 86 400 000 000) − 25 569 days |
| Boolean | `Boolean` | non-zero = true |
| Binary | `Binary` | base64 text (strict RFC 4648, whitespace ignored) |
| Variant / Automatic / unknown | `Int64` / `Float64` / `Utf8` by storage | |

A string dictionary behind a numeric/date logical type is returned as `Utf8` (no
parsing). Fully BLANK columns keep the logical Arrow type.

### 7.6 Tables and limits

`decode_table` = model columns in model order (row-number column skipped), names from
the model, partitions concatenated in storage order; each column must have exactly
`TableStorage::row_count` rows. Columns are decoded on up to 8 scoped threads for
tables with ≥ 65,536 rows. `decode_all_with_diagnostics` / `open_pbix_data` replace a
failing column with an all-BLANK column (`VPQ001`), skip tables that fail or whose
columns all fail (`VPQ003`), and stop at `max_total_bytes` (`VPQ004`).
`DecodeLimits::DEFAULT`: 2²⁸ rows per column/table (an RLE run can declare any row
count), 2³¹ dictionary entries, 4 GiB dictionary text, 2 GiB per string column
(`Utf8` offsets are `i32`), 16 GiB total; `SMALL` for fuzzing.

### 7.7 Verification and performance

*(samples)* Every table and column of the three committed samples (9 + 10 + 11 tables,
69 + 36 + 70 columns: every logical type but Binary, value encodings with magnitudes
0.0001 and 10, an all-BLANK column, calculated tables) and of the downloaded
AdventureWorks sample (10 tables incl. two calculation groups, 62 columns): row count,
Arrow type, null count, distinct count and SHA-256 of a canonical serialization
identical to pbixray 0.15.5
(`tools/reference_hashes.py`; only hashes/counts are stored, in
`tests/data/reference_hashes/`). Every dictionary has `Statistics_DistinctStates`
entries (minus one when the column has nulls).

Performance (Apple Silicon, release): `open_pbix_data` of the sample (XPress9, ABF,
metadata and every column) ~4.9 ms median of 30 (perf scenario P06). Synthetic 10 M rows
(10-bit hybrid, 1,000-entry Huffman dictionary): IDF ~5 ms, `Utf8` materialisation
~52 ms, `DateTime` ~17 ms. ~150k mutated real/synthetic inputs ran through
`fuzz_vertipaq` and full decoding without a panic.

The reader skips the row-number column (`XM123`, its values are the row positions), refuses
`XMREGeneral` and unknown compression classes (`Unsupported` error) and real dictionaries
with 4-byte elements, does not decode the `.hidx` hash index or the `H$` sort-order tables
(values do not need them; the writers of §7.8–§7.10 produce them) and returns plain Arrow
arrays, not `DictionaryArray`s.

### 7.8 Column encoder (`src/vertipaq/encode/`)

Ported from BIcraft (provenance headers in the files). It is the inverse of §7.1–§7.4. The
`.hidx` file and the `H$` tables now have writers (here and in §7.9), though the reader
above still does not decode them.

**Input.** `encode_column(values, logical, options)` takes one partition's rows in storage
order:

- the values are `CellValue`s, which `cells_from_arrow` builds from an Arrow array;
- `logical` is the TOM data type: String, Int64, Double, Decimal, DateTime, Boolean or
  Binary. `Variant`, `Automatic` and unknown types are refused.

It returns an `EncodedColumn`: the `.idf` and `.idfmeta`, an optional `.dictionary` (hash
encoding) and `.hidx` (value encoding), and `ColumnStats`. The stats carry what the
`ColumnStorage`, `DictionaryStorage`, `SegmentMapStorage` and `AttributeHierarchyStorage`
rows need.

`encode_column_with_ids` also returns each row's data id, which the system tables (§7.9)
consume. The caller chooses the file names and writes the metadata rows.

`EncodeOptions::default()` reproduces what Desktop does by default:

| Choice | Default (observed on engine-written files) |
|---|---|
| Encoding (`EncodingRequest::Auto`) | Value for Decimal, and for Int64 with ≤ 20 rows per distinct value, when the ids fit below 2^31; hash otherwise (Double, DateTime, String, Boolean, Binary included) |
| Hash ids | First-occurrence order from 3 (2 = blank). `dictionary_seed` keeps an edited column's existing ids |
| Value ids | `(id + BaseId) / Magnitude`. The smallest value gets id 3 |
| `Magnitude` | Int64/Decimal: `10^-k` for the largest `k` dividing every value. Double (on request): `10^k` for the smallest `k` ≤ 15 that makes every value an exact integer |
| Segments | 1,048,576 rows (`DEFAULT_SEGMENT_ROWS`; Analysis Services uses 2^23) |
| Hybrid RLE | Runs of ≥ 64 equal ids become RLE entries; everything between is bit-packed |
| Bit-packed sub-segment | Relative to the segment minimum, or to the null id 2 when the segment has blanks. Width = bits of the largest relative value. Room for one extra value |
| RLE allocation | The next power of two above the used entries, at least 16 |
| `bookmark_bits` | The smallest `b` with `2^b × (entries + 1) ≥ 10 × (records + 1)`, fitted on 401 engine-written segments; 1 on an empty segment |
| `CS.base_id` | 1 (calculated-table columns; calculated columns had 0; meaning unknown) |
| Long dictionaries | 4-byte elements when every value fits, else 8 |
| String pages | Fewer than 2^19 UTF-16 units each, terminators included. Huffman-coded from 8,192 units, when the page has two distinct symbols |
| `.hidx` | Written for value-encoded columns (Desktop does when the attribute hierarchy is materialized) |

**Files.**

- `.idfmeta`: written the way the reader parses it (§7.2). The `CSDOs` entries are written
  as offset then words, the order seen in engine files. The reader's `SegmentDataObject`
  calls the first field `size`.
- `.dictionary`: hash headers `(algorithm, entry size, bin size, locals)`:

  | Dictionary | Header |
  |---|---|
  | Long | `(−1, 8, 64, 6)` |
  | Wide long, real | `(−1, 16, 64, 3)` |
  | String | `(0, 8, 64, 6)` |

  The bin count is −1. String pages have mask 1 when compressed.
- Huffman: canonical, length-limited to 15 bits. A single character set is used when every
  unit shares its high byte. The buffer keeps one spare 16-bit word, as Desktop's.
- A hash column of only blanks has no `.dictionary`.
- `.hidx` ([MS-XLDM] §2.3.3), one entry per distinct data id, blank included:
  - hash = the id; key = its rank;
  - bin = the top `log2(bins)` bits of `id × 0x12B9B6A5`;
  - bins: the smallest power of two ≥ 16 with `entries ≤ 4.5 × bins`;
  - six local entries per bin, then overflow;
  - the statistics flag set, with zero statistics.
- **RowNumber** (`encode_row_number`, `encode_row_number_from` for later partitions):
  - one XM123 RLE entry `(0xFFFFFFFF, rows)` per segment, `bookmark_bits` 24;
  - ids `3 + first_row …`, so row numbers continue across partitions;
  - value encoding, `BaseId` −3, `Magnitude` 1.

**Stats.**

- `ColumnStorage.Statistics_DistinctStates` is the distinct count. For value encoding, the
  blank counts when there is a `.hidx`; without one, it is the id range.
- `Statistics_OriginalMinSegmentDataID` is 2, or `0x8000_0000` on hash columns of only
  blanks.
- `DictionaryStorage.Size` follows the engine's in-memory hash table:
  - exact for 4-byte longs, and for strings without bin overflow;
  - a lower bound for 8-byte keys, whose hash is unknown;
  - observed constants for value encoding (144) and for hash columns of only blanks;
  - `None` only on overflow.
- `ColumnStats::rle_runs` and `others_rle_runs` are per partition. The engine sums them over
  every partition.

**Determinism and limits.**

- The output depends only on the values and options.
- Every size and id is checked: overflow, more than `max_rows` rows, or ids reaching
  `u32::MAX` give a `VertipaqError`, never a panic.
- Text containing U+0000 is refused, because uncompressed pages terminate strings with NUL.

**Deviations and open points.**

- Binary is stored as base64 text in a string dictionary, which is what the reader expects
  (§7.5). The `Statistics_DBType` 128 that goes with it has not been seen in an
  engine-written file.
- DateTime values are OLE days in an `f64`. They are exact to the microsecond only up to
  about 2079: the reader rounds `fraction × 86,400,000,000`.
- A value-encoded Double whose `Magnitude` is below 1 can read back with a one-ulp error:
  the reader divides by the magnitude.
- The reader decodes `NoSplit` segments from `min_data_id` instead of the segment base
  (§7.9).
- The caller canonicalizes text before encoding (`system::TextStorage::canonicalize`), which
  is what makes the engine store values that differ only by case as one.

*(tests)* There are 49 unit tests: 26 in `src/vertipaq/encode/tests.rs` and 23 in the encoder's
modules. The column tests encode, then decode with this crate's reader. They cover:

- every logical type, blanks, and an all-blank column;
- hash and value encoding, forced parameters, and seeded ids;
- RLE and bit-packed segments, and multiple segments;
- plain and Huffman string pages (single and multi character set), and page splits;
- empty columns, RowNumber, `.hidx` layout, and dictionary sizes.

`tests/abf_writer.rs` additionally decodes 5,000-row columns (three segments each) from a
new `DataModel` after an XPress9 round trip.

### 7.9 System tables (`src/vertipaq/system/`)

Ported from BIcraft (provenance headers in the files). The builders return a
`SystemTableData`: the stored columns plus `records_per_segment` (all records in one
segment). `encode(i)` / `encode_system_column` writes the column's `.idf` and `.idfmeta`:

- one plain `XMRENoSplit<width>` block per segment, never hybrid RLE;
- sub-compression class 1;
- statistics holding the blank id 2;
- room for one extra value, as the engine allocates.

Each table's observed `TableStorage.Settings`, `TableStorage.Version`, `SegmentMapStorage.Type`
and per-column `ColumnStorage.Settings` are on `SystemTableKind` and `SystemColumn`.

| Table | Columns (width, `ColumnStorage.Settings`) | Content |
|---|---|---|
| `H$<table>$<column>` (`build_attribute_hierarchy[_with]`) | `POS_TO_ID` (32, 7); `ID_TO_POS` (32, 5) for hash columns only | The data ids in sort order, and each id's position. Sorting is blank first, numbers by value, text by the collation, `false` < `true`, binary by its base64 text, with an optional sort-by column. `MaterializationType` is 0 with `ID_TO_POS`, 1 without (value columns, which get a `.hidx` instead) |
| `R$<table>$<relationship>` (`build_relationship_index`) | `INDEX` (narrowest width that fits the to-table rows, 3) | For each data id of the from column, the to-table row with the same key, or −1. The value is stored +1. The table also reports unmatched keys (`RelationshipIndexStorage.Flags`) |
| `U$<table>$<hierarchy>` (`build_user_hierarchy`) | `MULTI_LEVEL_ID` (32, 16), `PARENT_POS` (32, 8), `FIRST_CHILD_POS` (32, 9), `CHILD_COUNT` (32, 17); `BinaryCharacters` 10240 | One node per distinct member combination, level by level, in attribute-hierarchy order. Columns that can be −1 are stored +1. `level_definition` gives `HierarchyStorage.LevelDefinition` |

`distinct_members(values, ids)` turns `encode_column_with_ids` output into the builders'
input. `AttributeHierarchy::from_members` rebuilds a stored hierarchy.

**Reader quirk.** `decode_idf` adds the segment's `min_data_id` (2 here) to `NoSplit`
values, instead of the base. Tests that decode system tables with the reader subtract 2.

**Collation.** `pbi-locale` has no collation, so this module has its own and there is no new
layer edge. `Collation::for_culture` gives every culture the engine's case-insensitive "word
sort" as observed black-box on Power BI Desktop 2.161's engine (ADR-0011; `ORDER BY` over
`UNICHAR` values and `<` over short strings, for U+0009–U+017F, the combining marks
U+0300–U+036F, U+2010–U+205E and the currency signs; `word_sort.rs`). Texts compare level by
level:

1. primary weights: blanks (space, then U+00A0, tab, line feed, carriage return), symbols
   (ASCII punctuation in code-point order without `'`, `-` and `+<=>`; Latin-1 punctuation,
   quotes, currency signs; then `+<=>` and the other Latin-1 symbols), U+0080–U+009F, digits
   (`½` before `1`, `²` with `2`), then letters; case and accents are ignored, `æ` `œ` `ß`
   `þ` `ĳ` are two letters, `ŋ` `ſ` `ŧ` letters of their own;
2. accents, left to right, in the engine's accent order (`a` < `ª` < `á` < `à` < `â` < `ä`;
   a combining mark weighs as the precomposed letter: `e` + U+0301 = `é`);
3. U+007F, apostrophe, hyphen and the dashes U+2010–U+2015, which have no primary weight:
   by position, then kind (`ab` < `a'b` < `a-b` < `ab-` < `ac`, `coop` < `co-op` < `cop`);
4. case, lowercase first (the engine compares case-insensitively; this only orders texts it
   finds equal), then UTF-16 code units.

U+00AD, U+034F, U+202A–U+202E, U+20B6–U+20C0 and the control characters are ignored. The
probe's whole single-character order, its 2215 primary-equal pairs and its 7826 orders of
ignorables are reproduced. Not modelled: characters outside the probed ranges keep their
category (blank, symbol, digit, letter) and follow the observed ones of it by code point (the
engine's order of other scripts' symbols and digits is not known); French backward accents;
culture-tailored letters.

`TextStorage` says which texts the engine stores as one value, and relationship keys match
on it:

- texts that differ only by case are one value: ASCII case for `en-US`, the collation for
  other cultures;
- imported values also lose the control characters that XML does not allow, and their
  trailing blanks;
- values computed by DAX keep their trailing blanks.

*(tests)* There are 16 unit tests, and 14 integration tests in `tests/system_tables.rs`. The
integration tests encode `H$`, `R$` and `U$` tables, decode them with this crate's reader, and
check engine-shaped expectations: sort orders, −1 bias, multiple segments, referential
violations, and level definitions.

### 7.10 DataModel builder and editor (`src/datamodel/`)

Ported from BIcraft (provenance headers in the files); the format facts are those of §3.1,
§5.4, §7.8 and §7.9 and of the ABF writer, put together. Models are TMSL JSON (a `model`
object or a database object), as for the metadata writer; values are `CellValue`s
(`TableValues::from_batch` takes an Arrow `RecordBatch` through `cells_from_arrow`).

| Entry point | Does |
|---|---|
| `empty_data_model(_at)(model)` | the image of a brand-new database: header, `ADDITIONAL_LOG`, `PARTITIONS`, `<id>.1.db.xml`, `0.CryptKey.bin`, the fresh `metadata.sqlitedb` (§5.4), `LOG`; XPress9-framed |
| `build_data_model(_at)(model, data)` | `empty_data_model_at`, then every table, column, relationship, hierarchy and the rest of the model added by the editor as if the user had added them to an empty file (one `TableValues` per table, calculated tables included, calculated columns as columns) |
| `set_partition_queries(_at)(part, queries)` | sets the M query of named tables' partitions, nothing else (a table written from a stand-in empty source gets its real query back) |
| `DataModelEditor::open(part, limits)` | an existing part (XPress9 within `limits`, or a plain ABF) and its stored model (`base()`, `row_count`, `partition_rows`, `column_values`, `column_sort_order`) |
| `changes(model)`, `changes_refreshing(model, refresh)` | the structural differences (`Changes`): tables added, removed, renamed, replaced (partitions changed, a calculated column's expression or data type changed, a data column's data type or `sourceColumn` changed, or refreshed); columns added, removed, renamed (a replaced table's own column and hierarchy changes are part of its replacement); relationships and user hierarchies added and removed |
| `write(_at)`, `write_partitioned`, `write_refreshed` | the new part. The caller gives values for every table in `Changes::tables_needing_data` and every added column (`StructuralData`); other tables keep their stored files |

**Stages of a structural write.** (1) Every new column is encoded (§7.8) with its `H$`
table (§7.9); relationship keys come from the new values or are decoded from the backup, and
each new relationship gets its `R$` index, each new user hierarchy its `U$` table. (2) The
metadata writer (§5.4, `structural_renamed_at`) writes the rows, renames first, and returns the
ABF files to remove and add. (3) A replaced table is written in two stages: removed with the
relationships that touch it, then added back under the same name, lineage tags, measures and
relationships. (4) The backup is re-packed (`AbfWriter`) and compressed like the input
(uncompressed stays uncompressed). Without structural changes the write is the metadata-only
`apply`.

**Checks.** Each encoded column is decoded again and must give back its values (one id per
distinct stored value); the metadata writer reads back what it wrote; the new backup parses and
its model loads; a compressed part is decompressed and compared with the backup. Nothing is
returned when a check fails (`DataModelError::Verify`). Inputs are bounded: at most `MAX_ROWS`
(2²⁸, the decoder's default) rows per table; a part is decompressed within the caller's
`Limits`; sizes and counts use checked arithmetic.

**Refusals** (`DataModelError::Structural`, every problem joined): a table or column without
values, columns of different lengths, values the column type cannot hold
(`ColumnValues::coerce_to` does the engine's conversions first), a blank or duplicate key on
the "one" side of a relationship (under the culture's `TextStorage`), partition row counts that
do not add up, and whatever the metadata writer refuses (§5.4).

**Model input.** A table the stored model keeps but whose TMSL lists no row-number column
(TMSL from `pbi-model` and Desktop's `DataModelSchema` leave it out) keeps its stored one. The
fresh build keeps a database `id` given in the database object (a GUID) and uses the model's
`compatibilityLevel` (default 1606) and culture (LCID, default 1033) in the database object.

*Checked in Desktop* (writer check GT-6, Power BI Desktop 2.161): the Acme Outfitters PBIX
built by `convert.pbix` mode `full` opens without a repair prompt. Unrefreshed, so the engine
answers from these files, it gives the recorded results of all 649 cases of the four Acme
corpora (exactly, or within the 1e-9 tolerance and the unordered-rows rule of the ground-truth
README), and the same results as a Desktop refresh for 190 `ORDER BY` queries over the model's
columns (two differ in the last digit of a sum).

*Deviations from Desktop (and from the BIcraft original):* text sort orders use §7.9's
collation (the observed word sort; other scripts and tailorings approximated); rows are stored
in source order (the engine reorders the rows of a segment for compression, so an unordered
query lists rows or groups in another order, and floating-point sums can differ in the last
digit); storage names follow §5.4; the database key is derived from the clock; binary values
sort by their base64 text; a part whose ABF uses `ApplyCompression` or CRCs is not edited; the
SQLite page layout is not Desktop's (§5.4); calculation items cannot be added or removed in
place (replace the table). Not ported: BIcraft's parallel encoding of tables ahead of the
write, and its tests with more than one million rows.

*(tests)* `src/datamodel/tests.rs`: a model built from scratch (every column type, blanks,
calculated table and column, relationship, user hierarchy, role, measures) reads back with
`open_pbix_data` and `load_model`; the same inputs give the same bytes; an empty model;
`from_batch`; refusals; structural edits (add, remove, rename, replace) round-trip; multiple
segments and partitions; partition queries. `pbi-core`'s `tests/pbix.rs` and `pbi-ops`'s
`tests/save.rs` write the Acme Outfitters model and its data and the Microsoft samples, reopen
them and compare the expected values.