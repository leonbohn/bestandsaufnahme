self:
{ config, lib, pkgs, ... }:
let
  cfg = config.services.bestandsaufnahme;
  inherit (lib) mkEnableOption mkOption mkIf types;
in
{
  options.services.bestandsaufnahme = {
    enable = mkEnableOption "Bauwerksdoku annotation server";
    package = mkOption {
      type = types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
    };
    dataDir = mkOption {
      type = types.path;
      default = "/var/lib/bea";
      description = "originals/, rooms/, backups/, cache/ live here. Back up originals/ and rooms/, not cache/.";
    };
    listenAddress = mkOption { type = types.str; default = "127.0.0.1"; };
    port = mkOption { type = types.port; default = 3000; };
    previewMaxEdge = mkOption { type = types.ints.positive; default = 2000; };
    exportMaxEdge = mkOption { type = types.ints.positive; default = 3000; };
    virtualHost = mkOption {
      type = types.nullOr types.str;
      default = null;
      description = "Domain; sets up nginx with ACME, TLS and basic auth.";
    };
    externalAuth = mkEnableOption "authentication handled outside this module (e.g. oauth2-proxy on the vhost)";
    basicAuthFile = mkOption {
      type = types.nullOr types.path;
      default = null;
      description = "htpasswd file, as a runtime path (sops/agenix), never a store path.";
    };
  };

  config = mkIf cfg.enable {
    assertions = [{
      assertion = cfg.virtualHost == null || cfg.basicAuthFile != null || cfg.externalAuth;
      message = "services.bestandsaufnahme: virtualHost requires basicAuthFile or externalAuth (the app has no auth of its own).";
    }];

    users.users.bea = { isSystemUser = true; group = "bea"; };
    users.groups.bea = { };
    systemd.tmpfiles.rules = [ "d ${cfg.dataDir} 0750 bea bea -" ];

    systemd.services.bestandsaufnahme = {
      wantedBy = [ "multi-user.target" ];
      after = [ "network.target" ];
      path = [ pkgs.typst ]; # export, phase 2
      environment = {
        DATA_DIR = cfg.dataDir;
        LISTEN = "${cfg.listenAddress}:${toString cfg.port}";
        PREVIEW_MAX_EDGE = toString cfg.previewMaxEdge;
        EXPORT_MAX_EDGE = toString cfg.exportMaxEdge;
      };
      serviceConfig = {
        ExecStart = lib.getExe cfg.package;
        User = "bea";
        Group = "bea";
        Restart = "on-failure";
        ReadWritePaths = [ cfg.dataDir ];
        ProtectSystem = "strict";
        ProtectHome = true;
        PrivateTmp = true;
        PrivateDevices = true;
        NoNewPrivileges = true;
        ProtectKernelTunables = true;
        ProtectControlGroups = true;
        RestrictAddressFamilies = [ "AF_INET" "AF_INET6" "AF_UNIX" ];
        RestrictNamespaces = true;
        MemoryDenyWriteExecute = true;
        LockPersonality = true;
        SystemCallFilter = [ "@system-service" ];
      };
    };

    services.nginx = mkIf (cfg.virtualHost != null) {
      enable = true;
      virtualHosts.${cfg.virtualHost} = {
        enableACME = true;
        forceSSL = true;
        basicAuthFile = cfg.basicAuthFile;
        extraConfig = ''
          client_max_body_size 2G;
          proxy_request_buffering off;
        '';
        locations."/".proxyPass = "http://${cfg.listenAddress}:${toString cfg.port}";
      };
    };
  };
}
