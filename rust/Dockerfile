# The Rust version of Seerr as a container: one program with its pages, styles
# and translations inside. Build from the top of the repository:
#   docker build -f rust/Dockerfile --build-arg COMMIT_TAG=$(git rev-parse HEAD) .
FROM rust:1.97-bookworm AS build
ARG COMMIT_TAG=local
ARG BUILD_BRANCH=main
ENV COMMIT_TAG=${COMMIT_TAG} BUILD_BRANCH=${BUILD_BRANCH}
WORKDIR /src
# What the program takes in from the rest of the repository
COPY public ./public
COPY seerr-api.yml ./seerr-api.yml
COPY server/i18n ./server/i18n
COPY src/assets ./src/assets
COPY src/i18n ./src/i18n
COPY rust ./rust
RUN cd rust && cargo build --release --locked

FROM debian:bookworm-slim
RUN apt-get update \
  && apt-get install -y --no-install-recommends ca-certificates tzdata \
  && rm -rf /var/lib/apt/lists/* \
  && groupadd --gid 1000 seerr \
  && useradd --uid 1000 --gid 1000 --home-dir /app --no-create-home seerr \
  && mkdir -p /app/config \
  && touch /app/config/DOCKER \
  && chown -R seerr:seerr /app
COPY --from=build /src/rust/target/release/seerr /usr/local/bin/seerr
# The same user, folder and settings as the Node.js image, so a volume from it works
USER seerr:seerr
WORKDIR /app
ENV NODE_ENV=production PORT=5055
EXPOSE 5055
CMD ["seerr"]
