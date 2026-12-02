FROM rust:1.99.1-trixie@sha256:09027f873d45b8ecd1dc86f1fa13b7a62b875c961f017a0e331267b350430137 AS chef

WORKDIR /usr/local/src/ferriskey-operator

RUN cargo install cargo-chef --version 0.1.77 --locked

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
COPY --from=planner /usr/local/src/ferriskey-operator/recipe.json recipe.json
RUN cargo chef cook --release --recipe-path recipe.json

COPY . .
RUN cargo build --release --locked --bin ferriskey-operator

FROM gcr.io/distroless/cc-debian13:nonroot@sha256:08476c244888bfb425bae1ae4dd7c17f093e972aab8426883d97f3c6f280f7c1

COPY --from=builder /usr/local/src/ferriskey-operator/target/release/ferriskey-operator /usr/local/bin/

ENTRYPOINT ["ferriskey-operator"]
