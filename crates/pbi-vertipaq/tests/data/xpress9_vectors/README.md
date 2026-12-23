# XPress9 test vectors

`*.x9` are XPress9 streams written by Microsoft's XPress9 C encoder
(`microsoft/Extensible-Storage-Engine`, `dev/ese/src/_xpress9` at
`7030fe7407615160e54d152e4ef704eede2fdd7e`, MIT License, see
`crates/pbi-vertipaq/LICENSE-MIT-microsoft-xpress9`), compiled by the BIcraft project as a test
oracle and taken from BIcraft (<https://github.com/digorpeptra/BIcraft>, MIT) at
`688fe948a6b41111b88e6b553aa31bd065201773`. See `crates/pbi-vertipaq/REFERENCES.md`.

The inputs are synthetic and not stored: `tests/xpress9_common/mod.rs` regenerates each one from
a seeded splitmix64 generator (`zeros`, `random`, `text`, `struct`, `mixed`), exactly like the C
driver that wrote the vectors. `tests/xpress9_vectors.rs` checks that the decoder reproduces every
input and that the encoder writes every vector byte for byte.

`manifest.txt` has one line per vector, whitespace-separated:

| Column | Meaning |
|---|---|
| `name` | File name without `.x9` |
| `kind` | `stream` (bare blocks), `dm_single` or `dm_multi` (a `DataModel` stream) |
| `gen`, `size`, `seed` | Input generator, input length in bytes, generator seed |
| `maxwin` | `max_window_size_log2` the encoder was created with |
| `window` … `maxstream` | `EncoderParams`: window log2, MTF entries, lookup depth, optimization level, minimum pointer and MTF match lengths, `max_stream_length` |
| `chunk` | Bytes per `compress` call (`0`: one call) |
| `pt pp mt mp` | `dm_multi` only: prefix threads, prefix chunks per thread, main threads, main chunks per thread |

Every session uses seed `0x0123456789abcdef` (`DEFAULT_SESSION_SEED`); the C driver ran without
`Xpress9Flag_UseSSE2`.

The 102-byte banners of `dm_single.x9` and `dm_multi.x9` were rewritten in place to Power BI
Desktop's signatures (`SINGLE_THREADED_SIGNATURE` and `MULTI_THREADED_SIGNATURE`, UTF-16LE,
NUL-padded). The banner is outside every checksum; the rest of each file is the C encoder's
output.
