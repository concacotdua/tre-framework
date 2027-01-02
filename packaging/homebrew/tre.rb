class Tre < Formula
  desc "Tre Framework CLI — zero-hydration Rust + TSX web framework powered by Gióng"
  homepage "https://github.com/concacotdua/tre-framework"
  version "0.4.0"
  license "MIT"

  on_macos do
    on_arm do
      url "https://github.com/concacotdua/tre-framework/releases/download/v#{version}/tre-aarch64-apple-darwin.tar.gz"
      sha256 "REPLACE_WITH_MACOS_ARM64_SHA256"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/concacotdua/tre-framework/releases/download/v#{version}/tre-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "REPLACE_WITH_LINUX_AMD64_SHA256"
    end

    on_arm do
      url "https://github.com/concacotdua/tre-framework/releases/download/v#{version}/tre-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "REPLACE_WITH_LINUX_ARM64_SHA256"
    end
  end

  def install
    bin.install "tre"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/tre --version")
  end
end
