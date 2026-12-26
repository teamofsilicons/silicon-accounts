# syntax=docker/dockerfile:1
# The Silicon Accounts service as one small image: `serve` runs it, `migrate` prepares the database
# once before a new version. It holds one program and nothing else: no shell, no website (that one
# is on Vercel), no settings and no secrets. deploy/pods/README.md says how to run it.

# The same Rust as rust-toolchain.toml, which stays out of the build so nothing is downloaded twice.
FROM rust:1.98.0-bookworm AS rust
WORKDIR /src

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

FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /out/server /server
# Every network interface; 127.0.0.1, the default elsewhere, would be reachable only from inside.
ENV ACCOUNTS_BIND_ADDR=0.0.0.0:8080
EXPOSE 8080
ENTRYPOINT ["/server"]
CMD ["serve"]
