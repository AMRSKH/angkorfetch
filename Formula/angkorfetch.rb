class Angkorfetch < Formula
  desc "Fast, cross-platform system fetch tool"
  homepage "https://github.com/AMRSKH/angkorfetch"
  # No explicit `version` stanza: Homebrew scans it from the vX.Y.Z path segment
  # of the URLs below, and `brew audit --strict` rejects restating it.
  license "MIT"

  on_macos do
    on_arm do
      url "https://github.com/AMRSKH/angkorfetch/releases/download/v1.2.2/angkorfetch-macos-aarch64.tar.gz"
      sha256 "f05c5f68db83329ad3fe3822183e8641a82b2c104f25af81f2f4d584f023e644"
    end

    on_intel do
      url "https://github.com/AMRSKH/angkorfetch/releases/download/v1.2.2/angkorfetch-macos-x86_64.tar.gz"
      sha256 "9069637720bcee5ca6189c7a9c45ff14ac0406a6cbc2584f5ecf8e9cdc738e21"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/AMRSKH/angkorfetch/releases/download/v1.2.2/angkorfetch-linux-aarch64.tar.gz"
      sha256 "f25a0e7327b5447a8a54faac8b7abd6fb9bf15031f393f44799cfb53ca19c61f"
    end

    on_intel do
      url "https://github.com/AMRSKH/angkorfetch/releases/download/v1.2.2/angkorfetch-linux-x86_64.tar.gz"
      sha256 "0500df8b5ac65aceef0e0e98f76b97e1bc3b0097130b45977f5486839a096b83"
    end
  end

  def install
    bin.install "angkorfetch"
  end

  test do
    assert_match "AngkorFetch", shell_output("#{bin}/angkorfetch --version")
  end
end
