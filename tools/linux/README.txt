Open Arcade loader for Linux x86_64, full package: the launcher, GE-Proton and the Wine
prefixes with the games' Windows runtimes installed. Nothing is downloaded at the first start.
(Batocera has its own GE-Proton: use open-arcade-loader.tar.gz there.)

  tar xf open-arcade-loader-linux-full.tar.zst     (needs the zstd package)

  ./arcade-loader                the frontend (games list, controls, launch)
  ./arcade-loader run <dump>     launch a game from its dump folder or .squashfs image

- glibc 2.39 or later (Ubuntu 24.04, Fedora 40, Debian 13...), a Vulkan driver. Run it as your
  own user, not with sudo, from a folder you can write to.
- wine-prefix/<name>.base are the prefixes as released; each one is copied to
  wine-prefix/<name> at its games' first start.
- Update: extract the new package over this folder. The prefixes are replaced at the next
  start, the games' saves in them, saves/ and userprofiles/ kept. launcher.yaml is overwritten.
  An older GE-Proton left in wine-runners/ can be deleted.

Settings: launcher.yaml (this folder), per game: userprofiles/<system>/<game>.yaml.
