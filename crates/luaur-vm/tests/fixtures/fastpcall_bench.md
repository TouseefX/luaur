# FASTPCALL interpreter microbenchmark

This is a synthetic one-million-iteration `pcall` loop over a small Lua
function, including the correctness assertions. It is not an FPS or Android
benchmark. The `.v14.bc` fixture is generated from the adjacent `.luau` with
official Luau 0.746 (tag commit `12a6ba75883272c79b66b59815efef4c574196f6`):

```sh
luau-compile --binary -O2 --fflags=LuauCompileFastpcall=true \
  fastpcall_bench.luau > fastpcall_bench.v14.bc
cargo test --locked --release -p luaur-vm --test bytecode_version \
  bench_fastpcall_fallback -- --ignored --nocapture
luau -O2 --fflags=LuauCompileFastpcall=true,LuauFastpcall=false fastpcall_bench.luau
luau -O2 --fflags=LuauCompileFastpcall=true,LuauFastpcall=true fastpcall_bench.luau
```

Baseline on a shared x86_64 Intel Xeon 2.60 GHz sandbox, not PGO: luaur
commit `f9f70836` release interpreter with normal-call fallback median 55.6 ms
(5 samples); C++ Luau 0.746 CMake Release interpreter with fast path disabled
median 64.9 ms, and enabled median 41.3 ms (5 each). Process and build
configurations differ; these are indicative, not a controlled production
comparison. Safeenv was enabled on the luaur VM; the Luau CLI uses its own
normal global setup. Neither was run with `--codegen`.

An experimental fusion of the `GETIMPORT` fallback into `FASTPCALL` was
benchmarked in alternating runs, but was not retained: 12-sample medians were
56.8 ms for the baseline versus 60.1 ms for the fusion, with substantial
shared-runner noise. Those measurements predate the experimental synthetic protected-call handler.
To compare the current interpreter's opt-in fast path and fallback in yieldable
threads, use `cargo test --locked --release -p luaur-vm --test fastpcall_optimized
benchmark_fastpcall_against_fallback -- --ignored --nocapture`. Compare both
with the C++ commands above under matched conditions; this is a synthetic
microbenchmark, not evidence of Android performance.

The separate `prune_pcall` fixture tests reusing a Parent-read function instead
of allocating one closure per item, motivated by an Android host GUI prune loop.
With luaur commit `198dfc11` (VM sources unchanged since the Rove-pinned
`a213a96c`), release interpreter on shared x86_64, six sequential paired
samples over 750,000 reads: old median 61.3 ms, reused-function median 48.0 ms.
This is a synthetic benchmark, not a FASTPCALL implementation or Android FPS.
The fixture checks both successful and throwing reads. Rebuild its bytecode with
`luau-compile --binary -O2 --fflags=LuauCompileFastpcall=true`, and run
`cargo test --locked --release -p luaur-vm --test bytecode_version bench_prune_reused_pcall -- --ignored --nocapture`.
