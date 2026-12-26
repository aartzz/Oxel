# For Homebrew, once a release is public: `brew bump-cask-pr` or a tap of our own takes it from here.
# The version and the sum come from the release's SHA256SUMS.
cask "oxel" do
  version "0.1.0"
  sha256 :no_check

  url "https://github.com/froziiik/Oxel/releases/download/v#{version}/Oxel-#{version}.dmg",
      verified: "github.com/froziiik/Oxel/"
  name "Oxel"
  desc "Native client for GitHub with a full git client"
  homepage "https://github.com/froziiik/Oxel"

  livecheck do
    url :url
    strategy :github_latest
  end

  depends_on macos: ">= :ventura"

  app "Oxel.app"

  zap trash: [
    "~/.config/oxel",
    "~/Library/Application Support/Oxel",
  ]
end
