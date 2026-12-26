# For a tap, which is a repository of its own (`manurueda/homebrew-chispa`, with this as `Formula/chispa.rb`). Nobody has
# made it yet. Each release changes the version in the address and the hash, which is in the `.sha256` next to the program.
class Chispa < Formula
  desc "Fast answers about Rust that stock Rust confirms behind"
  homepage "https://github.com/manurueda/chispa"
  url "https://github.com/manurueda/chispa/releases/download/v0.1.0/chispa-aarch64-apple-darwin"
  sha256 "0000000000000000000000000000000000000000000000000000000000000000"
  license any_of: ["MIT", "Apache-2.0"]

  depends_on arch: :arm64
  depends_on :macos

  def install
    bin.install "chispa-aarch64-apple-darwin" => "chispa"
  end

  test do
    assert_equal "chispa #{version}", shell_output("#{bin}/chispa --version").strip
  end
end
