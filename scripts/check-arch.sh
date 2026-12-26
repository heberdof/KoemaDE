#!/bin/sh
# Builds the Arch Linux image and runs `cargo build` and `cargo test` for the
# whole workspace inside it. Exits non-zero if the image, the build or a test
# fails. The repository is mounted read-only; the container's build directory
# and Cargo cache live under ${XDG_CACHE_HOME:-~/.cache}/koema/arch,
# apart from the host's target directory, so neither invalidates the other.
# The host's /dev/udmabuf is passed in, with its group, for the tests that make
# dmabufs without a GPU.
set -eu

repo_root=$(cd "$(dirname "$0")/.." && pwd)
cache_dir="${XDG_CACHE_HOME:-$HOME/.cache}/koema/arch"
image=koema-check:arch

# Created here so they belong to the invoking user, not to the Docker daemon (root).
# One target directory per checkout: git worktrees sharing one overwrite each
# other's builds of the workspace crates.
target_name=target-$(printf '%s' "$repo_root" | cksum | cut -d' ' -f1)
mkdir -p "$cache_dir/home" "$cache_dir/cargo-home" "$cache_dir/$target_name"

# Empty build context: the Dockerfile copies nothing from the repository.
docker build -t "$image" --build-arg UID="$(id -u)" --build-arg GID="$(id -g)" - < "$repo_root/scripts/arch.Dockerfile"

# CARGO_TARGET_DIR overrides the host path in an untracked .cargo/config.toml.
# `--cfg arch_container` leaves out, as ignored with their reason, the tests that need user
# namespaces (bwrap, pasta) or the user's systemd: the sandboxes of the AppImage reader, of the AUR
# builds and of the Flatpak helper. A Docker container allows neither without privileges; those
# tests run in the host's suite and on the installed system.
# nofile: the Shell's window tests hold many whole sessions in one process, more open files than the
# soft limit a container gets from the Docker daemon (2048 on a machine where they fell).
# PATH is the installed system's (/etc/profile): Docker's puts /usr/sbin, a link to /usr/bin on
# Arch, first, and a program found there has another path than on the KoemaOS.
exec docker run --rm \
    --user "$(id -u):$(id -g)" \
    --device /dev/udmabuf \
    --group-add "$(stat -c %g /dev/udmabuf)" \
    --ulimit nofile=1048576:1048576 \
    -e KOEMA_ARCH_CONTAINER=1 \
    -e RUSTFLAGS="--cfg arch_container" \
    -e PATH=/usr/local/sbin:/usr/local/bin:/usr/bin \
    -e HOME=/cache/home \
    -e CARGO_HOME=/cache/cargo-home \
    -e CARGO_TARGET_DIR="/cache/$target_name" \
    -v "$cache_dir:/cache" \
    -v "$repo_root:/src:ro" \
    -w /src \
    "$image" \
    sh -c 'rustc --version && cargo build --workspace --locked \
        && cargo test --workspace --locked --no-fail-fast'
