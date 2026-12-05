# Template for a Homebrew tap (copy to the tap repo's Casks/ when the first notarised release exists).
# Nothing here is published: no release exists yet, so `version` and the URL are placeholders until the owner ships one.
cask "snapeye" do
  version "1.0.0"
  sha256 :no_check

  url "https://github.com/blaineam/SnapEye/releases/download/v#{version}/SnapEye-#{version}.dmg"
  name "SnapEye"
  desc "Screenshot and screen recording tool for the menu bar"
  homepage "https://github.com/blaineam/SnapEye"

  depends_on macos: ">= :sonoma"
  depends_on arch: :arm64

  app "SnapEye.app"

  zap trash: [
    "~/Library/Preferences/com.blainemiller.snapeye.plist",
    "~/Library/Application Support/SnapEye",
    "~/Library/Saved Application State/com.blainemiller.snapeye.savedState",
  ]
end
