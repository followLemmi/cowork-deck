# Built here so that no toolchain is installed on the machine.
FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock* ./
COPY src src
RUN cargo build --release -j 4
COPY clock.c .
RUN cc -O2 -shared -fPIC -o /clock.so clock.c

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends iptables iproute2 ca-certificates conntrack && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/iroh-link /clock.so /usr/local/bin/
