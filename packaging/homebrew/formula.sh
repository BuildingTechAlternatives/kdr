#!/usr/bin/env bash
# Print the Homebrew formula for a published kdr release (reads its SHA256SUMS):
#   publish/homebrew/formula.sh 0.2.0 > Formula/kdr.rb   (in BuildingTechAlternatives/homebrew-tap)
set -euo pipefail
V="${1:?version, e.g. 0.2.0}"
BASE="https://github.com/BuildingTechAlternatives/kdr/releases/download/v$V"
SUMS="$(curl -fsSL "$BASE/SHA256SUMS")"
sum() { awk -v a="$1" '$2 == a { print $1 }' <<<"$SUMS"; }
cat <<EOF
class Kdr < Formula
  desc "Every coding agent side by side in one terminal"
  homepage "https://github.com/BuildingTechAlternatives/kdr"
  version "$V"
  license "PolyForm-Noncommercial-1.0.0"

  on_macos do
    on_arm do
      url "$BASE/kdr-darwin-arm64"
      sha256 "$(sum kdr-darwin-arm64)"
    end
    on_intel do
      url "$BASE/kdr-darwin-x86_64"
      sha256 "$(sum kdr-darwin-x86_64)"
    end
  end

  on_linux do
    on_arm do
      url "$BASE/kdr-linux-aarch64"
      sha256 "$(sum kdr-linux-aarch64)"
    end
    on_intel do
      url "$BASE/kdr-linux-x86_64"
      sha256 "$(sum kdr-linux-x86_64)"
    end
  end

  def install
    bin.install Dir["kdr-*"].first => "kdr"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/kdr --version")
  end
end
EOF
