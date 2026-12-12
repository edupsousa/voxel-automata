{
  description = "voxel-automata dev shell (Rust nightly, wgpu/winit libs, Windows cross-compile)";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    fenix = {
      url = "github:nix-community/fenix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs = { nixpkgs, fenix, ... }:
    let
      system = "x86_64-linux";
      pkgs = import nixpkgs { inherit system; };
      f = fenix.packages.${system};

      toolchain = f.combine [
        (f.complete.withComponents [
          "cargo"
          "rustc"
          "rust-src"
          "rustfmt"
          "clippy"
          "miri" # `make miri`
          "rust-analyzer"
        ])
        # Std for `make windows` (MinGW / GNU ABI, no MSVC SDK needed)
        f.targets.x86_64-pc-windows-gnu.latest.rust-std
      ];

      mingw = pkgs.pkgsCross.mingwW64;

      # Loaded at runtime (dlopen) by winit and wgpu.
      graphicsLibs = with pkgs; [
        wayland
        libxkbcommon
        vulkan-loader
        libglvnd
        libx11
        libxcursor
        libxi
        libxrandr
      ];
    in
    {
      devShells.${system}.default = pkgs.mkShell {
        name = "voxel-automata";

        nativeBuildInputs = [ toolchain ] ++ (with pkgs; [
          gcc
          pkg-config
          cmake
          mold
          cargo-nextest # `make test` / `make ci`
          ffmpeg # `make gifs`
          gnumake
        ]);

        buildInputs = graphicsLibs;

        RUST_SRC_PATH = "${toolchain}/lib/rustlib/src/rust/library";

        shellHook = ''
          export LD_LIBRARY_PATH="${pkgs.lib.makeLibraryPath graphicsLibs}''${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"

          # Without a system GPU driver stack (non-NixOS, e.g. WSL), use Mesa's software
          # Vulkan (lavapipe) so wgpu finds an adapter. Set VK_DRIVER_FILES to override.
          if [ -z "$VK_DRIVER_FILES" ] && [ ! -e /run/opengl-driver ]; then
            export VK_DRIVER_FILES="${pkgs.mesa}/share/vulkan/icd.d/lvp_icd.x86_64.json"
          fi

          # x86_64-pc-windows-gnu: MinGW-w64 linker and C compiler, by absolute path (not in
          # nativeBuildInputs: its setup hook would point CC at the cross compiler).
          export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER="${mingw.stdenv.cc}/bin/x86_64-w64-mingw32-gcc"
          export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS="-L native=${mingw.windows.pthreads}/lib"
          export CC_x86_64_pc_windows_gnu="${mingw.stdenv.cc}/bin/x86_64-w64-mingw32-gcc"
          export AR_x86_64_pc_windows_gnu="${mingw.stdenv.cc.bintools}/bin/x86_64-w64-mingw32-ar"
          export PATH="$PATH:${mingw.stdenv.cc.bintools}/bin"

          echo "voxel-automata dev shell - $(rustc --version)"
        '';
      };
    };
}
