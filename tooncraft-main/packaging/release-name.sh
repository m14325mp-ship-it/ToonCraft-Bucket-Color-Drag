#!/usr/bin/env bash
# The names the Release workflow (.github/workflows/release.yml) gives what it builds, appended to
# the file named (the job's $GITHUB_OUTPUT) as key=value lines:
#
#   stem=        the files' stem: tooncraft-<version> for a release, tooncraft-<version>-nightly.
#                <date>.<n> for a nightly, tooncraft-test-<commit date>-<commit> for a test build
#   version=     the desktop packages' version: <version> for a release, <version>-nightly.<date>.
#                <n> for a nightly, <version>-test.<commit time> for a test build, so each test
#                build's installer and .deb replace the one before
#   app=         the version the app itself shows (the Android version name, the Help card, the
#                log): <version>-nightly.<date>.<n> for a nightly, else <version>
#   tag=         the release's tag: v<version>, or v<version>-nightly.<date>.<n>
#   title=       the GitHub release's title: the tag for a release, "ToonCraft <tag> (nightly)"
#   release=     true for a release or a nightly, false for a test build
#   prerelease=  true for a nightly (a pre-release, never the latest), else false
#
# <version> is tooncraft.version in android/gradle.properties, the one place the version comes
# from (the Android app's version name, the desktop app's, the Help card's). A release is
# RELEASE=true: a pushed tag v<version>, which must name the version gradle.properties has, or a
# run by hand with release on, which must be on main. A nightly is a pushed tag
# v<version>-nightly.<YYYYMMDD>.<n>: the same version, the day it was built and that day's build
# number (1, 2, ...); gradle.properties stays as it is. Anything else refuses, so nothing goes out
# under a number the app doesn't show.
#
# Usage: packaging/release-name.sh <file>   (the GITHUB_* variables as a workflow run has them)
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="${1:?usage: release-name.sh <file to append the names to>}"
fail() {
  echo "::error::$1"
  exit 1
}

listed="$(sed -n 's/^tooncraft\.version=//p' "$ROOT/android/gradle.properties" | tr -d '\r' | head -n 1)"
SEMVER='^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?$'
printf '%s' "$listed" | grep -Eq "$SEMVER" ||
  fail "android/gradle.properties says tooncraft.version=$listed, not a version like 1.2.3 or 1.2.3-beta"
# what a nightly's tag adds to v<version>: the day (YYYYMMDD) and that day's build number
NIGHTLY='^-nightly\.[0-9]{4}(0[1-9]|1[0-2])(0[1-9]|[12][0-9]|3[01])\.[1-9][0-9]*$'

if [ "${RELEASE:-false}" = true ]; then
  app="$listed"
  if [ "${GITHUB_REF_TYPE:-}" = tag ]; then
    tag="${GITHUB_REF_NAME:-}"
    case "$tag" in v*) ;; *) fail "a release's tag starts with v (v$listed), not '$tag'" ;; esac
    rest="${tag#v"$listed"}"
    if [ "$rest" = "$tag" ]; then
      fail "the tag is $tag but android/gradle.properties says tooncraft.version=$listed: set it there (one commit), then tag that commit v<version>"
    elif [ -n "$rest" ]; then
      case "$rest" in -nightly*) ;; *)
        fail "the tag is $tag but android/gradle.properties says tooncraft.version=$listed: a release is tagged v$listed, a nightly v$listed-nightly.<YYYYMMDD>.<n>" ;;
      esac
      printf '%s' "$rest" | grep -Eq "$NIGHTLY" ||
        fail "a nightly's tag is v$listed-nightly.<YYYYMMDD>.<n>, the day it was built and that day's build number (v$listed-nightly.20261205.1), not '$tag'"
      app="$listed$rest"
    fi
  else
    [ "${GITHUB_REF:-}" = refs/heads/main ] ||
      fail "a release run by hand is made from main, not ${GITHUB_REF:-an unknown ref}"
    tag="v$listed"
  fi
  if [ "$app" = "$listed" ]; then
    title="$tag" prerelease=false kind=release
  else
    title="ToonCraft $tag (nightly)" prerelease=true kind=nightly
  fi
  {
    echo "stem=tooncraft-$app"
    echo "version=$app"
    echo "app=$app"
    echo "tag=$tag"
    echo "title=$title"
    echo "release=true"
    echo "prerelease=$prerelease"
  } >>"$OUT"
  echo "ToonCraft $app: $kind $tag"
else
  commit="${GITHUB_SHA:-$(git -C "$ROOT" rev-parse HEAD)}"
  {
    echo "stem=tooncraft-test-$(git -C "$ROOT" log -1 --format=%cs)-${commit::7}"
    echo "version=$listed-test.$(TZ=UTC git -C "$ROOT" log -1 --date=format-local:%Y%m%d%H%M --format=%cd)"
    echo "app=$listed"
    echo "tag=v$listed"
    echo "title=v$listed"
    echo "release=false"
    echo "prerelease=false"
  } >>"$OUT"
  echo "ToonCraft $listed: test build of ${commit::7}"
fi
