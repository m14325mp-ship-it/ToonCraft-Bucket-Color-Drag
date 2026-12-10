#!/usr/bin/env bash
# Checks packaging/release-name.sh (the names it gives a release, a nightly and a test build, and
# the tags it refuses) and packaging/nightly-notes.sh (a nightly's notes, in a throwaway repository).
# Run it from anywhere in a checkout: bash packaging/release-test.sh
set -uo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
v="$(sed -n 's/^tooncraft\.version=//p' "$HERE/../android/gradle.properties" | tr -d '\r' | head -n 1)"
out="$(mktemp)"
repo="$(mktemp -d)"
trap 'rm -rf "$out" "$repo"' EXIT
failed=0

# names <ref type> <ref name> <ref> <release on>: runs the script, its names in $out
names() {
  : >"$out"
  GITHUB_REF_TYPE="$1" GITHUB_REF_NAME="$2" GITHUB_REF="$3" RELEASE="$4" GITHUB_SHA=0123456789abcdef \
    "$BASH" "$HERE/release-name.sh" "$out" >/dev/null
}
# expect <what> <key=value>...: the last run's names hold each key=value line
expect() {
  local what="$1" line
  shift
  for line in "$@"; do
    grep -qxF -- "$line" "$out" || { echo "FAIL $what: no '$line' in: $(tr '\n' ' ' <"$out")"; failed=1; }
  done
}
good() {
  local what="$1" type="$2" tag="$3" ref="$4" release="$5"
  shift 5
  if names "$type" "$tag" "$ref" "$release"; then expect "$what" "$@"; else echo "FAIL $what: refused"; failed=1; fi
}
bad() {
  local tag="$1"
  if names tag "$tag" "refs/tags/$tag" true; then
    echo "FAIL tag $tag: taken ($(tr '\n' ' ' <"$out"))"
    failed=1
  elif [ -s "$out" ]; then
    echo "FAIL tag $tag: refused but wrote names"
    failed=1
  fi
}

good "release tag" tag "v$v" "refs/tags/v$v" true \
  "stem=tooncraft-$v" "version=$v" "app=$v" "tag=v$v" "title=v$v" "release=true" "prerelease=false"
good "release by hand" branch main refs/heads/main true \
  "stem=tooncraft-$v" "version=$v" "app=$v" "tag=v$v" "title=v$v" "release=true" "prerelease=false"
for n in 1 2 12; do
  t="v$v-nightly.20261205.$n"
  good "nightly $t" tag "$t" "refs/tags/$t" true \
    "stem=tooncraft-$v-nightly.20261205.$n" "version=$v-nightly.20261205.$n" "app=$v-nightly.20261205.$n" \
    "tag=$t" "title=ToonCraft $t (nightly)" "release=true" "prerelease=true"
done
good "nightly at the year's end" tag "v$v-nightly.20261231.3" "refs/tags/v$v-nightly.20261231.3" true \
  "app=$v-nightly.20261231.3" "prerelease=true"
good "test build" branch some-branch refs/heads/some-branch false \
  "app=$v" "tag=v$v" "release=false" "prerelease=false"
grep -Eq "^stem=tooncraft-test-[0-9]{4}-[0-9]{2}-[0-9]{2}-0123456$" "$out" || { echo "FAIL test build stem"; failed=1; }
grep -Eq "^version=$v-test\.[0-9]{12}$" "$out" || { echo "FAIL test build version"; failed=1; }

# a release by hand only from main
if names branch other refs/heads/other true; then echo "FAIL release by hand from a branch: taken"; failed=1; fi
# tags that are neither the version nor a nightly of it
for t in "$v" "v$v.1" "v${v}x" "v$v-test.20261205.1" "v$v-Nightly.20261205.1" "v$v-nightly" \
  "v$v-nightly." "v$v-nightly.20261205" "v$v-nightly.20261205." "v$v-nightly.2026125.1" \
  "v$v-nightly.202612051.1" "v$v-nightly.20261305.1" "v$v-nightly.20261200.1" "v$v-nightly.20261232.1" \
  "v$v-nightly.20261205.0" "v$v-nightly.20261205.01" "v$v-nightly.20261205.1.2" "v$v-nightly.20261205.1-x" \
  "v$v-nightly.20261205.x" "v$v-nightly-20261205.1" "v$v-nightly.20261205.1 " "v9.9.9" "v9.9.9-nightly.20261205.1" \
  "vv$v" "nightly"; do
  bad "$t"
done


# nightly-notes.sh, in a repository of its own: a release, a merged branch, two nightlies
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 GITHUB_REPOSITORY=owner/repo
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@t GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@t
U=https://github.com/owner/repo
git -C "$repo" init -q -b main
# each commit a second after the one before
n=0
d() {
  n=$((n + 1))
  export GIT_AUTHOR_DATE="@$((1765000000 + n)) +0000" GIT_COMMITTER_DATE="@$((1765000000 + n)) +0000"
}
c() { d && git -C "$repo" commit -q --allow-empty -m "$1"; }
c "feat: the first"
git -C "$repo" tag v1.0.0
c "fix: one (#3)"
git -C "$repo" switch -q -c side
c "fix: on a branch"
git -C "$repo" switch -q main
d && git -C "$repo" merge -q --no-ff -m "merge: the branch" side
git -C "$repo" tag v1.0.0-nightly.20261205.1
c "perf: two"
git -C "$repo" tag -a -m two v1.0.0-nightly.20261206.1
notes() { (cd "$repo" && "$BASH" "$HERE/nightly-notes.sh" "$@") >"$out" || { echo "FAIL notes $*: exit $?"; failed=1; }; }
# expect_notes <what> <the notes, line by line>
expect_notes() {
  local what="$1"
  shift
  diff <(printf '%s\n' "$@") "$out" >/dev/null || { echo "FAIL notes $what:"; diff <(printf '%s\n' "$@") "$out"; failed=1; }
}
# the first line of every nightly's notes: what a nightly is, and the commit it was built from
about() {
  local full
  full="$(git -C "$repo" rev-parse "$1^{commit}")"
  echo "These are in-development builds between releases, to test fixes and features that might be implemented for major releases; feedback is welcome. Source: [${full:0:7}]($U/commit/$full)"
  echo
  echo "Nightly builds are (not stable)."
}
notes v1.0.0-nightly.20261205.1
expect_notes "after a release" "$(about v1.0.0-nightly.20261205.1)" "" "A full list of changes from the previous release (v1.0.0) is available through the [Git commit log between the releases]($U/compare/v1.0.0...v1.0.0-nightly.20261205.1)."
notes v1.0.0-nightly.20261206.1
expect_notes "after a nightly" "$(about v1.0.0-nightly.20261206.1)" "" "A full list of changes from the previous release (v1.0.0-nightly.20261205.1) is available through the [Git commit log between the releases]($U/compare/v1.0.0-nightly.20261205.1...v1.0.0-nightly.20261206.1)."
notes v1.0.0-nightly.20261206.2 main~1
expect_notes "on the same commit as the one before" "$(about main~1)" "" "A full list of changes from the previous release (v1.0.0-nightly.20261205.1) is available through the [Git commit log between the releases]($U/compare/v1.0.0-nightly.20261205.1...v1.0.0-nightly.20261206.2)."
notes v1.0.0
expect_notes "with no release before" "$(about v1.0.0)"
if [ "$failed" = 0 ]; then echo "release-name.sh: all names right, every bad tag refused; nightly-notes.sh: notes right"; fi
exit "$failed"
