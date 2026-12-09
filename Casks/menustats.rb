cask "menustats" do
  version "1.0.7"
  sha256 "78c9950a81c310cd12b2f94381937d4828541c97dac7742c8af85a63a9cceacb"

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
