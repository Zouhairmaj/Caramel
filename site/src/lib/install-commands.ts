// The install lines shown in the docs (CAR-218), checked against site/src/install.sh and
// install.ps1. The *_PHONE variants break the line with « \ » so it fits a 360 px screen.

export const UNIX_INSTALL = "curl -fsSL https://caramel.video/install | sh";
export const UNIX_INSTALL_PHONE = "curl -fsSL \\\n  https://caramel.video/install \\\n  | sh";
export const UNIX_INSTALL_BETA = "curl -fsSL https://caramel.video/install | sh -s -- --beta";
export const UNIX_INSTALL_BETA_PHONE = "curl -fsSL \\\n  https://caramel.video/install \\\n  | sh -s -- --beta";
export const WINDOWS_INSTALL = "irm https://caramel.video/install | iex";
export const SYNOLOGY_SOURCE = "https://caramel.video/synology";

// Linux, for every user of the machine (CAR-256): the binary in /usr/local/bin and a system
// service, as printed by `install.sh --help`.
export const LINUX_INSTALL = "curl -fsSL https://caramel.video/install | sudo sh";
export const LINUX_INSTALL_PHONE = "curl -fsSL \\\n  https://caramel.video/install \\\n  | sudo sh";

// Docker (CAR-256), checked against packaging/docker/Dockerfile and README.md. `latest`
// only exists once a stable release has the image: until then, `beta`.
export const DOCKER_IMAGE = "ghcr.io/zouhairmaj/caramel:beta";
