{
  description = "Bauwerksdoku";
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  inputs.crane.url = "github:ipetkov/crane";

  outputs = { self, nixpkgs, crane }:
    let
      forAll = f: nixpkgs.lib.genAttrs [ "x86_64-linux" "aarch64-linux" ] (s: f nixpkgs.legacyPackages.${s});
    in {
      packages = forAll (pkgs:
        let
          craneLib = crane.mkLib pkgs;
          args = {
            src = ./.;
            strictDeps = true;
            nativeCheckInputs = [ pkgs.typst ]; # the export test compiles a real PDF
            meta.mainProgram = "bestandsaufnahme";
          };
        in {
          # Dependencies are their own derivation: rebuilt only when Cargo.toml/Cargo.lock or the toolchain change.
          default = craneLib.buildPackage (args // { cargoArtifacts = craneLib.buildDepsOnly args; });
        });
      nixosModules.default = import ./nix/module.nix self;

      devShells = forAll (pkgs: {
        default = pkgs.mkShell {
          packages = with pkgs; [ cargo rustc clippy rustfmt rust-analyzer gcc typst ];
        };
      });
    };
}
