# The CI runner

**CI is switched off until this runner is registered.** Every job in
`.github/workflows/ci.yml` carries `if: false` and reports as skipped, which
GitHub counts as passed. Until then the same commands are run by hand before a
merge. Once the runner is online, delete the `if: false` of `frontend` and of
`rust`.

`.github/workflows/ci.yml` is written to run on our own machine, not on
GitHub's: a virtual machine with Ubuntu 24.04, under a runner with the label
`cowork-deck`. Both jobs, `frontend` and `rust (linux)`, go to it. One runner
takes one job at a time, so they run one after the other.

macOS is not tested. The job `rust (macos)` is switched off in the workflow and
only reports as skipped. `.github/workflows/release.yml` still uses GitHub's
machines, because an app for macOS can only be built on a Mac.

When the computer is off, jobs wait in GitHub's queue for up to 24 hours.

## Setting it up

A runner of a personal account belongs to one repository, so this one needs its
own directory and its own registration, also when the virtual machine already
serves another repository. The machine's user needs `sudo` without a password:
the first run installs the packages it needs.

On the computer that hosts the virtual machine, with `gh` signed in:

```sh
VM=orbius-ci
REPO=followLemmi/cowork-deck
TOKEN=$(gh api -X POST repos/$REPO/actions/runners/registration-token --jq .token)
URL=$(gh api repos/$REPO/actions/runners/downloads \
  --jq '.[] | select(.os == "linux" and .architecture == "x64") | .download_url')

multipass exec $VM -- bash -ec "
  mkdir -p ~/runner-deck && cd ~/runner-deck
  curl -fsSL '$URL' | tar xz
  ./config.sh --unattended --replace --url https://github.com/$REPO \
    --token $TOKEN --name cowork-deck-vm --labels cowork-deck --no-default-labels
  sudo ./svc.sh install ubuntu && sudo ./svc.sh start"
```

Then `gh api repos/followLemmi/cowork-deck/actions/runners --jq '.runners[] |
"\(.name) \(.status)"'` answers `cowork-deck-vm online`.

## What it keeps

Between runs the machine keeps `~/.npm`, `~/.cargo`, the installed packages and
the build in `~/.cache/cowork-deck/target`. The build starts again from nothing
once it passes 30 GB; deleting it by hand is always safe.

## The risk

A runner executes whatever a branch of this repository says. The repository is
private and only its owner pushes to it, and the runner sits in a virtual
machine so that a job reaches none of the host's files or keys. Before the
repository is ever made public, this has to change: anyone could then open a
pull request that runs code here.
