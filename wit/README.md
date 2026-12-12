# Vendored WASI 0.3.0 WIT

`deps/*.wit` are the WASI 0.3.0 interface definitions (packages `wasi:cli`, `wasi:clocks`,
`wasi:filesystem`, `wasi:http`, `wasi:random`, `wasi:sockets`, all `@0.3.0`) as shipped in the
`wasmtime-wasi-http` crate 51.0.1, the version the Pumpkin 0.3.0 server links. They come from the
WebAssembly WASI project (<https://github.com/WebAssembly/WASI>) and are licensed under the
Apache License 2.0 with LLVM exception (`LICENSE-Apache-2.0_WITH_LLVM-exception`), which is
compatible with this project's GPL-3.0. They are unchanged.

`world.wit` is PumpkinSkins's own: the two imports `src/http.rs` uses.
