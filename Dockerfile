# syntax=docker/dockerfile:1

ARG TARGETARCH

FROM scratch AS binaryen-amd64
ADD --checksum=sha256:2dc9c7813f5375db93d96ead4b78222fcc3e2677bbb832297af4797782a37489 \
	https://github.com/WebAssembly/binaryen/releases/download/version_133/binaryen-version_133-x86_64-linux.tar.gz /binaryen.tar.gz

FROM scratch AS binaryen-arm64
ADD --checksum=sha256:89c07ea56faf38d0fbecf36ca8ec0721756716185f265b568e133d427f299bf8 \
	https://github.com/WebAssembly/binaryen/releases/download/version_133/binaryen-version_133-aarch64-linux.tar.gz /binaryen.tar.gz

FROM binaryen-${TARGETARCH} AS binaryen

FROM rust:1.97.1-slim-trixie AS toolchain
RUN rustup target add wasm32-unknown-unknown
RUN --mount=from=binaryen,source=/binaryen.tar.gz,target=/tmp/binaryen.tar.gz \
	tar -xzf /tmp/binaryen.tar.gz -C /usr/local/bin --strip-components=2 binaryen-version_133/bin/wasm-opt
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates crates

FROM toolchain AS wasm-build
# The stripped module has no target_features section, so wasm-opt is given the features rustc enables.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
	--mount=type=cache,target=/src/target \
	RUSTFLAGS="-C target-feature=+simd128,+bulk-memory" \
		cargo build --locked -p fractura-markdown-ffi --target wasm32-unknown-unknown --profile wasm \
	&& mkdir -p /out \
	&& wasm-opt -O3 --enable-simd --enable-bulk-memory --enable-bulk-memory-opt --enable-nontrapping-float-to-int \
		--enable-sign-ext --enable-mutable-globals --enable-multivalue --enable-reference-types \
		--enable-call-indirect-overlong \
		target/wasm32-unknown-unknown/wasm/fractura_markdown_ffi.wasm -o /out/parser.wasm

FROM wasm-build AS build
RUN --mount=type=cache,target=/usr/local/cargo/registry \
	--mount=type=cache,target=/src/target \
	cargo build --locked -p fractura-markdown-ffi -p fractura-markdown-node --release \
	&& mkdir -p /out/native /out/node \
	&& cp target/release/libfractura_markdown_ffi.so /out/native/libfractura_markdown.so \
	&& cp target/release/libfractura_markdown_node.so /out/node/fractura_markdown.node
COPY include/fractura_markdown.h /out/include/

FROM build AS test
COPY bindings/c/smoke.c bindings/c/
RUN --mount=type=cache,target=/usr/local/cargo/registry \
	--mount=type=cache,target=/src/target \
	cargo test --locked --release --workspace \
	&& cc -std=c99 -Wall -Wextra -Wpedantic -Werror -I/out/include bindings/c/smoke.c \
		-L/out/native -lfractura_markdown -Wl,-rpath,/out/native -o /tmp/smoke \
	&& /tmp/smoke

FROM scratch AS wasm
COPY --from=wasm-build /out/parser.wasm /

FROM scratch AS artifacts
COPY --from=build /out/ /
