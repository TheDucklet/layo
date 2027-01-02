# Homebrew Formula for Layo (macOS Apple Silicon, macOS Intel, Linux x86_64)
# Tap usage: brew install TheDucklet/tap/layo
class Layo < Formula
  desc "Ultra-lightweight (~2 MB RAM), 100% offline automatic keyboard layout switcher"
  homepage "https://github.com/TheDucklet/layo"
  version "0.6.5"
  license "PolyForm-Noncommercial-1.0.0"

  on_macos do
    if Hardware::CPU.arm?
      url "https://github.com/TheDucklet/layo/releases/download/v#{version}/layo-macos-arm64"
    else
      url "https://github.com/TheDucklet/layo/releases/download/v#{version}/layo-macos-x86_64"
    end
  end

  on_linux do
    url "https://github.com/TheDucklet/layo/releases/download/v#{version}/layo-linux-x86_64"
  end

  def install
    bin.install Dir["layo-*"].first => "layo"
  end

  test do
    assert_match "layo #{version}", shell_output("#{bin}/layo --version")
  end
end
