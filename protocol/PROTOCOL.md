# FluidBeam Protocol — v1

Status: Phase 1 (core proof). This document versions with the code; breaking
changes bump the protocol version in the manifest message.

## Transport

- TCP, default port **53318**.
- Discovery: mDNS service type `_fluidbeam._tcp.local.` with TXT records
  `name` (device name), `fp` (first 12 hex chars of the identity
  fingerprint), `v` (protocol version). Manual IP:port always works as a
  fallback.

## Identity and handshake

- Each device owns a static X25519 keypair, generated once and persisted
  locally. The device fingerprint is `BLAKE3(public_key)` hex-encoded.
- Connections use the Noise Protocol Framework pattern
  **Noise_XX_25519_ChaChaPoly_BLAKE2s**: both sides send their static keys
  during the handshake, so the connection is mutually authenticated and
  encrypted with ChaCha20-Poly1305. The peer fingerprint is derived from
  the static key received in the handshake.
- Phase 1 does not yet pin peer keys (pairing/trust arrives with the apps);
  the fingerprint is surfaced so it can be compared out of band.

## Framing

- Every Noise message on the wire is prefixed with a little-endian `u32`
  length. Noise messages never exceed 65535 bytes.
- A logical FluidBeam message is split into pieces of at most 60,000 bytes
  of plaintext. Each piece plaintext starts with a 2-byte header:
  `kind: u8`, `flags: u8` (bit 0 = last piece of the logical message).
- Kinds: `1` = control (JSON), `2` = file chunk (binary), `3` = speed-test
  data (opaque bytes).

## Control messages (JSON, kind 1)

Tagged by `"type"` (snake_case):

| Type | Direction | Fields |
|---|---|---|
| `manifest` | sender → receiver | `protocol: 1`, `chunk_size: 1048576`, `files: [{rel_path, size, hash}]` |
| `resume` | receiver → sender | `files: [{bitmap: [u8], skip: bool}]` (same order as manifest) |
| `done` | sender → receiver | — (all missing chunks sent; also ends a speed test) |
| `complete` | receiver → sender | `received`, `skipped`, `bytes` |
| `speed_start` | client → server | `bytes` to expect |
| `speed_result` | server → client | `bytes` counted, `elapsed_ms` |
| `error` | either | `message` |

`rel_path` uses `/` separators and is relative. Receivers must reject
absolute paths, `..`/`.`/empty components, backslashes, and drive prefixes.

`hash` is the BLAKE3 hex digest of the whole file. `bitmap` bit *i* set
means the receiver already holds chunk *i*.

## Chunk frames (kind 2)

Payload: `file_index: u32 LE`, `chunk_index: u64 LE`, then the chunk bytes.
Chunk size is 1 MiB in v1 (last chunk of a file may be short). The sender
sends only chunks whose bit is clear in the receiver's resume bitmap, in
file order, then a `done` control message.

## Receiver state and resume

For destination file `X`, partial data lives in `X.fbpart` (preallocated to
the full size, chunks written at their offsets) and resume state in
`X.fbmeta.json` (`size`, `hash`, `chunk_size`, `bitmap`), updated after
every chunk. On a new manifest, matching state produces a non-empty resume
bitmap; mismatched state is discarded and the file restarts.

If `X` already exists with the same BLAKE3 hash, the receiver replies
`skip: true` and no chunks are sent (duplicate detection).

On `done`, the receiver verifies every non-skipped file: bitmap full and
BLAKE3 of `X.fbpart` equals the manifest hash. Only then is `X.fbpart`
renamed to `X` and the meta file deleted. Any failure leaves the partial
state in place for a later resume and is reported with an `error` message.

## Speed test

Client sends `speed_start {bytes}`, then that many bytes as kind-3 frames,
then `done`. Server counts bytes, replies `speed_result`. Both sides can
compute throughput; the payload travels through the same encrypted
connection as file data, so the result is the real encrypted ceiling.

## Security notes

- All payloads (manifest, chunks, speed data) are inside the Noise
  transport; nothing is sent in cleartext after the handshake.
- No cloud, account, or third-party server is involved at any point.
- Secrets and device private keys never leave the device and are never
  committed to the repository (enforced by `.gitignore`).
- Known Phase 1 limits: no peer-key pinning yet, one connection handles one
  transfer batch, single stream (parallel streams are a later phase).
