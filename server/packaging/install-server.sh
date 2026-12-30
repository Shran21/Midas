#!/bin/sh
# Installs the MIDAS server with PostgreSQL 18 and the eturnal relay, each from its own signed
# repository. Every repository key is checked against a fingerprint before it is trusted.
set -eu
umask 022

PGDG_APT_KEY=https://www.postgresql.org/media/keys/ACCC4CF8.asc
PGDG_APT_FINGERPRINT=B97B0AFCAA1A47F044F244A07FCC7D46ACCC4CF8
PGDG_RPM_KEY=https://yum.postgresql.org/keys/PGDG-RPM-GPG-KEY-RHEL
PGDG_RPM_FINGERPRINT=D4BF08AE67A0B4C7A1DBCCD240BCA2B408B40D20
ETURNAL_KEY=https://eturnal.net/repositories/eturnal.key
ETURNAL_FINGERPRINT=60CDF2819A9C6BD3FFAC4CFCF2D456E816F0D52B

fail() {
    echo "install-server: $*" >&2
    exit 1
}

usage() {
    echo "Usage: install-server.sh --repository <https URL> --fingerprint <key fingerprint>"
}

repository=
fingerprint=
while [ $# -gt 0 ]; do
    case "$1" in
        --repository) [ $# -ge 2 ] || fail "--repository needs a value"; repository=${2%/}; shift 2 ;;
        --fingerprint) [ $# -ge 2 ] || fail "--fingerprint needs a value"; fingerprint=$2; shift 2 ;;
        --help) usage; exit 0 ;;
        *) usage >&2; fail "unknown option: $1" ;;
    esac
done
fingerprint=$(printf %s "$fingerprint" | tr -d ' ' | tr '[:lower:]' '[:upper:]')
case "$repository" in
    https://?* | file:///?*) ;;
    *) usage >&2; fail "the repository must be an https:// or file:/// address" ;;
esac
case "$repository" in
    *[!A-Za-z0-9:/._~-]*) fail "the repository address has an unusual character" ;;
esac
printf %s "$fingerprint" | grep -Eqx '[0-9A-F]{40}' || fail "the fingerprint must be 40 hexadecimal digits"
[ "$(id -u)" = 0 ] || fail "run this as root"
[ "$(uname -m)" = x86_64 ] || fail "only x86_64 machines are supported"
[ -d /run/systemd/system ] || fail "systemd has to be running"

. /etc/os-release
case "$ID:${VERSION_ID:-}" in
    debian:12 | debian:13 | ubuntu:24.04 | ubuntu:26.04) family=apt ;;
    rocky:9 | rocky:9.* | rocky:10 | rocky:10.*) family=dnf; release=${VERSION_ID%%.*} ;;
    *) fail "supported systems: Debian 12 and 13, Ubuntu 24.04 and 26.04, Rocky Linux 9 and 10" ;;
esac

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Downloads a key and keeps it only when the file has exactly the expected one.
key() {
    curl --fail --silent --show-error --location --proto '=https,file' --proto-redir '=https' \
        --output "$work/key" "$1" || fail "cannot download $1"
    mkdir -p -m 700 "$work/gnupg"
    gpg --homedir "$work/gnupg" --batch --show-keys --with-colons "$work/key" >"$work/listing" 2>/dev/null ||
        fail "$1 is not a key"
    [ "$(grep -c '^pub:' "$work/listing")" = 1 ] || fail "$1 has more than one key"
    found=$(awk -F: '$1 == "fpr" { print $10; exit }' "$work/listing")
    [ "$found" = "$2" ] || fail "the key at $1 is not the expected one: $found"
    cp "$work/key" "$work/$3"
}

if [ "$family" = apt ]; then
    export DEBIAN_FRONTEND=noninteractive
    apt-get update
    apt-get install -y --no-install-recommends ca-certificates curl gnupg
    key "$repository/midas.asc" "$fingerprint" midas.asc
    key "$PGDG_APT_KEY" "$PGDG_APT_FINGERPRINT" pgdg.asc
    key "$ETURNAL_KEY" "$ETURNAL_FINGERPRINT" eturnal.asc
    install -d -m 755 /usr/share/keyrings
    source_list() { # name, address, suite
        install -m 644 "$work/$1.asc" "/usr/share/keyrings/$1-repository.asc"
        cat >"/etc/apt/sources.list.d/$1.sources" <<END
Types: deb
URIs: $2
Suites: $3
Components: main
Architectures: amd64
Signed-By: /usr/share/keyrings/$1-repository.asc
END
    }
    source_list midas "$repository/apt" stable
    source_list pgdg https://apt.postgresql.org/pub/repos/apt "$VERSION_CODENAME-pgdg"
    source_list eturnal https://deb.eturnal.net stable
    # Without this an unreachable or rejected repository would only be a warning.
    apt-get -o APT::Update::Error-Mode=any update
    apt-get install -y postgresql-18 eturnal midas-server
else
    command -v gpg >/dev/null || dnf install -y gnupg2
    key "$repository/midas.asc" "$fingerprint" midas.asc
    key "$PGDG_RPM_KEY" "$PGDG_RPM_FINGERPRINT" pgdg.asc
    key "$ETURNAL_KEY" "$ETURNAL_FINGERPRINT" eturnal.asc
    repository_file() { # name, address, further setting
        install -m 644 "$work/$1.asc" "/etc/pki/rpm-gpg/RPM-GPG-KEY-$1-repository"
        cat >"/etc/yum.repos.d/$1.repo" <<END
[$1]
name=$1
baseurl=$2
gpgkey=file:///etc/pki/rpm-gpg/RPM-GPG-KEY-$1-repository
gpgcheck=1
repo_gpgcheck=1
enabled=1
${3:-}
END
    }
    repository_file midas "$repository/rpm"
    # Rocky Linux 10 has packages of the same name with another layout; these have to win.
    repository_file pgdg "https://download.postgresql.org/pub/repos/yum/18/redhat/rhel-$release-x86_64" priority=10
    repository_file eturnal https://rpm.eturnal.net
    dnf install -y postgresql18-server eturnal midas-server
fi

echo
echo "The packages are installed. Next:"
echo "  1. cp /usr/share/midas/setup.example.toml /root/midas-setup.toml and fill it in"
echo "  2. midas-setup install --config /root/midas-setup.toml"
if command -v firewall-cmd >/dev/null; then
    echo "  3. firewall-cmd --permanent --add-service=midas && firewall-cmd --reload"
else
    echo "  3. open TCP 443, 8444 and 3478, UDP 3478 and 49152-65535 in the firewall"
fi
