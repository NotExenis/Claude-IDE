---
name: lang-docker
description: Practical guidance for writing Dockerfiles and Compose files: small, cacheable, secure images and sensible local setups. Use when creating or reviewing a Dockerfile, docker-compose file, or container build and run problems.
---

# Docker and Compose

## Dockerfile
- Pin base images to a specific version (not `latest`), and prefer small official or slim variants.
- Order layers from least to most frequently changing: copy dependency manifests and install first, copy source last, so rebuilds reuse the cache.
- Use multi-stage builds: build in a full image, copy only the result into a minimal runtime image.
- Run as a non-root user (`USER`). Do not put secrets in the image, in `ENV`, or in build arguments; mount or inject them at run time.
- Add a `.dockerignore` (version control data, build output, local env files, dependency folders).
- Combine related `RUN` steps, clean package-manager caches in the same layer, and use `COPY` rather than `ADD` unless you need its extra behavior.
- Use the exec form for `CMD`/`ENTRYPOINT` (`["app", "--flag"]`) so signals reach the process; consider `HEALTHCHECK`.

## Compose
- Name services clearly, set `restart` policies deliberately, and put configuration in environment variables or env files kept out of version control.
- Use named volumes for data that must survive, bind mounts for local development only, and `depends_on` with health conditions when order matters.
- Do not publish ports that only other containers need; let them talk over the Compose network by service name.

## Check
Build twice to confirm the cache works, run `docker image ls` for size, scan the image if a scanner is available, and confirm the container runs as non-root and stops cleanly.
