cask "menustats" do
  version "1.0.5"
  sha256 "828ec55fc464fd5f3e887822e5214e78dbed472e836c0f0411d319bca4e077a5"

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
