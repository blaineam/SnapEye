{
  description = "SnapEye: screenshots and screen recording from the tray";

  # Pinned, so a build is the same tomorrow. Update with `nix flake update`.
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/ac62194c3917d5f474c1a844b6fd6da2db95077d";

  outputs = { self, nixpkgs }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" ];
      forAll = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in {
      packages = forAll (pkgs:
        let
          gst = pkgs.gst_all_1;
          runtimeTools = [
            pkgs.xdg-utils pkgs.xclip pkgs.wl-clipboard pkgs.grim pkgs.pulseaudio
            (pkgs.lib.getBin gst.gstreamer)
          ];
        in {
          default = pkgs.rustPlatform.buildRustPackage {
            pname = "snapeye";
            version = "0.1.0";
            src = self;
            cargoLock.lockFile = ./Cargo.lock;
            cargoBuildFlags = [ "-p" "snapeye-app" "-p" "snapeye-cli" ];
            doCheck = false; # CI runs the test suites on real sessions (design/TESTING.md)

            nativeBuildInputs = [ pkgs.pkg-config pkgs.wrapGAppsHook3 ];
            buildInputs = [
              pkgs.webkitgtk_4_1 pkgs.gtk3 pkgs.libsoup_3 pkgs.librsvg pkgs.openssl
              pkgs.libayatana-appindicator pkgs.glib-networking
              gst.gstreamer gst.gst-plugins-base gst.gst-plugins-good gst.gst-plugins-bad
              gst.gst-plugins-ugly gst.gst-libav gst.gst-vaapi pkgs.pipewire
            ];

            postInstall = ''
              mv $out/bin/SnapEye $out/bin/snapeye
              install -Dm644 packaging/linux/io.github.blaineam.SnapEye.desktop \
                $out/share/applications/io.github.blaineam.SnapEye.desktop
              install -Dm644 packaging/linux/io.github.blaineam.SnapEye.metainfo.xml \
                $out/share/metainfo/io.github.blaineam.SnapEye.metainfo.xml
              for size in 32 128 256; do
                install -Dm644 crates/snapeye-app/icons/''${size}x''${size}.png \
                  $out/share/icons/hicolor/''${size}x''${size}/apps/io.github.blaineam.SnapEye.png
              done
            '';

            preFixup = ''
              gappsWrapperArgs+=(
                --prefix PATH : ${pkgs.lib.makeBinPath runtimeTools}
                --prefix LD_LIBRARY_PATH : ${pkgs.lib.makeLibraryPath [ pkgs.libayatana-appindicator ]}
              )
            '';

            meta = {
              description = "Screenshots and screen recording from the tray";
              homepage = "https://github.com/blaineam/SnapEye";
              license = pkgs.lib.licenses.agpl3Plus;
              platforms = systems;
              mainProgram = "snapeye";
            };
          };
        });
    };
}
