#!/bin/sh
# Make the submodules ready for editing: fetch them, put each on its main branch and let git in this
# checkout look after them. Run it after cloning, and again after a pull that moved submodules.
# Nothing of your own is lost: a submodule with changes or on another branch stays as it is.
set -eu
cd "$(dirname "$0")/.."

git config status.submoduleSummary true
git config diff.submodule log
# refuse to push a pointer to a commit that was not pushed
git config push.recurseSubmodules check

git submodule sync -q --recursive
# only those that are not there yet: `update` would move the others off their branch
git submodule status | sed -n 's/^-[0-9a-f]* \([^ ]*\).*/\1/p' | xargs -r git submodule update --init --jobs 8 --

git config -f .gitmodules --get-regexp '\.path$' | while read -r key path; do
	name=${key#submodule.}
	name=${name%.path}
	[ "$(git config -f .gitmodules "submodule.$name.branch" || true)" = main ] || continue
	pin=$(git rev-parse ":$path")
	(
		cd "$path"
		branch=$(git symbolic-ref -q --short HEAD || true)
		if [ -n "$(git status --porcelain)" ]; then
			echo "$path: has changes, left as it is"
			exit
		fi
		if [ -n "$branch" ] && [ "$branch" != main ]; then
			echo "$path: on branch $branch, left as it is"
			exit
		fi
		git cat-file -e "$pin^{commit}" 2>/dev/null || git fetch -q origin
		if git rev-parse -q --verify main >/dev/null; then
			git switch -q main
		else
			git switch -q -c main "$pin"
			git branch -q --set-upstream-to=origin/main
		fi
		if git merge-base --is-ancestor HEAD "$pin"; then
			git merge -q --ff-only "$pin"
		elif ! git merge-base --is-ancestor "$pin" HEAD; then
			echo "$path: main and the pinned commit have diverged, see git log"
		fi
	)
done
echo "submodules ready"
