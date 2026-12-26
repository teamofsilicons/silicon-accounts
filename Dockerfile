# syntax=docker/dockerfile:1
# The Silicon Accounts service as one small image: `serve` runs it, `migrate` prepares the database
# once before a new version. It holds one program and nothing else: no shell, no website (that one
# is on Vercel), no settings and no secrets. deploy/pods/README.md says how to run it.

# The Rust of rust-toolchain.toml; it is fetched here when the image has another one. Debian here and
# in the last stage must be the same: a program built on 13 doesn't start on 12.
FROM rust:1-trixie AS rust
WORKDIR /src
COPY rust-toolchain.toml .
RUN rustup toolchain install --no-self-update && rustc --version

# The list of libraries with empty crates around it. It changes only when a Cargo file changes, so
# the libraries below are built once and then come from Docker's cache.
FROM rust AS manifests
COPY . .
RUN find . -type f ! -name Cargo.toml ! -name Cargo.lock ! -path '*/src/lib.rs' ! -path '*/src/main.rs' \
        ! -path '*/src/bin/*.rs' -delete \
    && find . -path '*/src/lib.rs' -exec truncate -s 0 {} + \
    && for f in $(find . -path '*/src/main.rs' -o -path '*/src/bin/*.rs'); do echo 'fn main() {}' > "$f"; done

FROM rust AS build
COPY --from=manifests /src .
RUN cargo build --release --locked -p silicon-accounts-server --bin server
COPY . .
# Our own crates are newer than the empty ones above, whatever the dates of the files say.
RUN find crates vendor migrations -type f -exec touch {} + \
    && cargo build --release --locked -p silicon-accounts-server --bin server \
    && install -D target/release/server /out/server

FROM gcr.io/distroless/cc-debian13:nonroot
COPY --from=build /out/server /server
# Every network interface; 127.0.0.1, the default elsewhere, would be reachable only from inside.
ENV ACCOUNTS_BIND_ADDR=0.0.0.0:8080
# A lost setting must not switch the production checks off. A practice run sets `test` itself.
ENV ACCOUNTS_ENVIRONMENT=production
# Checking an STK takes 19 MiB. The C library would keep that after the check, once per thread; with
# this it gives every block of 128 KiB or more back at once.
ENV MALLOC_MMAP_THRESHOLD_=131072
EXPOSE 8080
ENTRYPOINT ["/server"]
CMD ["serve"]
