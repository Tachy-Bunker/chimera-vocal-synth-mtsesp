# MTS-ESP client (vendored)

`libMTSClient.h` and `libMTSClient.cpp` are copied unchanged from ODDSound's MTS-ESP repository
(`Client/` at commit f214739b8832e7f297cb9970d0c0efbf783f1462), under the 0BSD licence in `LICENSE`. They are the client API
that `src/mts.rs` wraps. The library they load at runtime (`libMTS`) is ODDSound's and is not
bundled. See docs/mts-esp.md.
