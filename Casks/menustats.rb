cask "menustats" do
  version "1.0.6"
  sha256 "a491bfebbd715deab73cb096b429d6f61a9b1e970d5f92a8c893073a0545cc42"

  url "https://github.com/stephanevdb/menustats/releases/download/v#{version}/MenuStats-#{version}-mac.zip"
  name "MenuStats"
  desc "Compact system stats in the menu bar"
  homepage "https://github.com/stephanevdb/menustats"

  depends_on macos: :sonoma

  app "MenuStats.app"

  # The app is self-signed rather than notarized, so clear the download quarantine
  # or Gatekeeper refuses to open it.
  postflight_steps do
    run "/usr/bin/xattr", args: ["-dr", "com.apple.quarantine", "{{appdir}}/MenuStats.app"]
  end

  uninstall quit: "com.stephanevdb.MenuStats"

  zap trash: "~/Library/Preferences/com.stephanevdb.MenuStats.plist"
end
