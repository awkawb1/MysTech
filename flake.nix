{
  description = "MysTech - a Rust reimplementation of the Anachronox engine";

  inputs.nixpkgs.url = "github:nixos/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      system = "x86_64-linux";
      pkgs = import nixpkgs { inherit system; };
      runtimeLibs = [
        pkgs.vulkan-loader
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
      devShells.${system}.default = pkgs.mkShell {
        buildInputs = [
          pkgs.cargo
          pkgs.rustc
          pkgs.rust-analyzer
          pkgs.clippy
          pkgs.rustfmt
        ] ++ runtimeLibs;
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
        # has for Wine/Proton).
        shellHook = ''
          export LD_LIBRARY_PATH="${pkgs.lib.makeLibraryPath runtimeLibs}:/run/opengl-driver/lib''${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
          if [ -d /run/opengl-driver/share/vulkan/icd.d ]; then
            export VK_ICD_FILENAMES="$(find /run/opengl-driver/share/vulkan/icd.d -name '*.json' | paste -sd: -)"
          fi
        '';
      };
    };
}
