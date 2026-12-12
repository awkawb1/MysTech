{
  description = "MysTech - a Rust reimplementation of the Anachronox engine";

  inputs.nixpkgs.url = "github:nixos/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      # Linux gets the full wgpu/winit runtime wiring; other systems get
      # the toolchain shell (format-crate work, tests, validators) with
      # the Linux-only windowing/audio packages omitted.
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "x86_64-darwin"
        "aarch64-darwin"
      ];
      pkgsFor = system: import nixpkgs { inherit system; };
    in
    {
      devShells = nixpkgs.lib.genAttrs systems (
        system:
        let
          pkgs = pkgsFor system;
          isLinux = pkgs.stdenv.hostPlatform.isLinux;
          runtimeLibs = [
            pkgs.vulkan-loader
          ]
          ++ pkgs.lib.optionals isLinux [
            # Mesa ICDs (incl. lavapipe software rasterizer) as a fallback when
            # the system has no /run/opengl-driver (see shellHook below).
            pkgs.mesa
            # Wayland + keyboard handling (winit)
            pkgs.wayland
            pkgs.libxkbcommon
            # X11 (winit x11-dl / x11rb + Vulkan X11/XCB surface)
            pkgs.libx11
            pkgs.libxcb
            pkgs.libxcursor
            pkgs.libxi
            pkgs.libxrandr
          ];
        in
        {
          default = pkgs.mkShell {
          buildInputs = [
            pkgs.cargo
            pkgs.rustc
            pkgs.rust-analyzer
            pkgs.clippy
            pkgs.rustfmt
            # Task runner (justfile) and VCS, so a bare `nix develop` is enough.
            pkgs.just
            pkgs.git
            # Native build probes used by some -sys crates (wayland/xkbcommon).
            pkgs.pkg-config
            # Vulkan ICD diagnostics (vulkaninfo).
            pkgs.vulkan-tools
          ]
          ++ pkgs.lib.optionals isLinux [
            # Audio output backends AudioOutput shells out to (pw-cat/pacat/aplay).
            pkgs.pipewire
            pkgs.pulseaudio
            pkgs.alsa-utils
          ]
          ++ runtimeLibs;
          # anox-render / anox-game (wgpu + winit) need to dlopen libvulkan.so.1 plus the
          # Wayland/X11/xkbcommon windowing libraries at runtime, and the Vulkan
          # loader needs to find a real ICD (the GPU vendor's driver) via
          # VK_ICD_FILENAMES - neither is wired up by a plain
          # `nix-shell -p`/`mkShell buildInputs` on NixOS, since runtime
          # dynamic linking doesn't search the Nix store by default and ICD
          # discovery isn't a Nix concept at all. This assumes a NixOS system
          # that populates /run/opengl-driver (true for any system with
          # hardware.graphics/opengl enabled, which a gaming-oriented NixOS
          # box - like the one this project was bootstrapped on - already
          # has for Wine/Proton). Without it, the packaged Mesa ICDs above
          # (incl. lavapipe) are used instead, so headless/CI shells work too.
          shellHook = pkgs.lib.optionalString isLinux ''
            export LD_LIBRARY_PATH="${pkgs.lib.makeLibraryPath runtimeLibs}:/run/opengl-driver/lib''${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
            if [ -d /run/opengl-driver/share/vulkan/icd.d ]; then
              export VK_ICD_FILENAMES="$(find /run/opengl-driver/share/vulkan/icd.d -name '*.json' | paste -sd: -)"
            elif [ -d ${pkgs.mesa}/share/vulkan/icd.d ]; then
              # No system graphics driver: fall back to the packaged Mesa
              # ICDs (incl. lavapipe software rendering for headless use).
              export VK_ICD_FILENAMES="$(find ${pkgs.mesa}/share/vulkan/icd.d -name '*.json' | paste -sd: -)"
            fi
          '';
          };
        }
      );
    };
}
