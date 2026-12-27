#!/usr/bin/env bash
set -euo pipefail

version=""
repo=""
arm64_sha256=""
macos_min="sequoia"
out_path=""

usage() {
  cat >&2 <<'EOF'
Usage: scripts/generate-homebrew-formula.sh --version <version> --repo <owner/name> --arm64-sha256 <sha256> [--macos-min <symbol>] [--out <path>]
EOF
  exit 2
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --version)
      [[ $# -ge 2 ]] || usage
      version="$2"
      shift 2
      ;;
    --repo)
      [[ $# -ge 2 ]] || usage
      repo="$2"
      shift 2
      ;;
    --arm64-sha256)
      [[ $# -ge 2 ]] || usage
      arm64_sha256="$2"
      shift 2
      ;;
    --macos-min)
      [[ $# -ge 2 ]] || usage
      macos_min="$2"
      shift 2
      ;;
    --out)
      [[ $# -ge 2 ]] || usage
      out_path="$2"
      shift 2
      ;;
    *)
      usage
      ;;
  esac
done

if [[ ! "${version}" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]]; then
  echo "error: invalid --version: ${version}" >&2
  exit 1
fi
if [[ ! "${repo}" =~ ^[A-Za-z0-9._-]+/[A-Za-z0-9._-]+$ ]]; then
  echo "error: invalid --repo: ${repo}" >&2
  exit 1
fi
if [[ ! "${arm64_sha256}" =~ ^[0-9a-f]{64}$ ]]; then
  echo "error: invalid --arm64-sha256 (expected 64 lowercase hex characters)" >&2
  exit 1
fi
if [[ ! "${macos_min}" =~ ^[a-z_]+$ ]]; then
  echo "error: invalid --macos-min: ${macos_min}" >&2
  exit 1
fi

formula="$(cat <<EOF
class Cluck < Formula
  desc "CLU compiler (kinda) and runtime library"
  homepage "https://github.com/${repo}"
  url "https://github.com/${repo}/releases/download/v${version}/cluck-${version}-aarch64-apple-darwin.tar.gz"
  sha256 "${arm64_sha256}"
  license "MIT"

  depends_on arch: :arm64
  depends_on "llvm@22"
  depends_on macos: :${macos_min}

  def install
    prefix.install "bin", "lib", "include"
    doc.install "THIRD_PARTY_NOTICES.txt"
  end

  test do
    assert_equal "cluck #{version}", shell_output("#{bin}/cluck --version").strip
    (testpath/"hello.clu").write <<~CLU
      start_up = proc ()
          stream\$putl(stream\$primary_output(), "hello from cluck")
      end start_up
    CLU
    system bin/"cluck", "build", "hello.clu", "-o", "hello"
    assert_equal "hello from cluck\n", shell_output("./hello")
  end
end
EOF
)"

if [[ -n "${out_path}" ]]; then
  mkdir -p "$(dirname "${out_path}")"
  printf '%s\n' "${formula}" > "${out_path}"
else
  printf '%s\n' "${formula}"
fi
