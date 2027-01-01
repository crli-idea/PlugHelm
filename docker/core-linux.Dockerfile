# syntax=docker/dockerfile:1.7
FROM ubuntu:22.04 AS build

RUN apt-get update \
    && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
       build-essential ca-certificates curl pkg-config libssl-dev \
    && rm -rf /var/lib/apt/lists/* \
    && curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
       | sh -s -- -y --profile minimal

ENV PATH="/root/.cargo/bin:${PATH}"
ENV CARGO_TARGET_DIR=/tmp/target
WORKDIR /src
COPY core ./core
RUN --mount=type=cache,target=/root/.cargo/registry \
    --mount=type=cache,target=/root/.cargo/git \
    --mount=type=cache,target=/tmp/target \
    cargo build --release --locked --manifest-path core/Cargo.toml

FROM ubuntu:22.04
COPY --from=build /tmp/target/release/plughelm /usr/local/bin/plughelm
COPY --from=build /tmp/target/release/plughelm-runtime /usr/local/bin/plughelm-runtime
VOLUME ["/var/lib/plughelm"]
WORKDIR /var/lib/plughelm
ENTRYPOINT ["/usr/local/bin/plughelm"]
