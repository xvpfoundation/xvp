# Maintaining XVP

How maintainers handle issues and pull requests. [CONTRIBUTING.md](../CONTRIBUTING.md) tells contributors what to expect, and [AGENTS.md](../AGENTS.md) tells their coding agents.

## Labels

| Label                                            | Meaning                                                   |
| ------------------------------------------------ | --------------------------------------------------------- |
| `help wanted`                                    | Decided and described well enough that somebody can do it |
| `good first issue`                               | The same, and it needs little knowledge of the project    |
| `core`, `web`, `apple`, `android`, `lab`, `site` | The area                                                  |
| `large change`                                   | This pull request may add more than 400 lines             |
| `check site`, `check android`, `check apple`     | Starts the longer check of that area on a pull request    |

## Issues

`help wanted` is the gate. Work is agreed on in the issue, where it costs a few sentences, and not in the pull request. Give the label only when the issue says:

- what is wrong or missing, and how to see it
- where in the code to begin
- when it is done, as something that a test or a person can check
- what does not belong to it
- which device or system it needs

Cut the work so that one pull request with fewer than 400 lines finishes it. The form **A task to take** asks for all of this. Keep work that needs taste, a decision about the public API or a rare device for yourself, or say so.

## Pull requests

1. Look at the size, the issue and the description, before you read any code. If one of them is wrong, close it with a link to [What we close](../CONTRIBUTING.md#what-we-close). Do not review what should not be there.
2. For somebody's first pull request, GitHub waits for **Approve workflows to run**. Look at the changed files first. Take care with `.github`, `script`, `xtask`, `build.rs`, `package.json` and Gradle files, because the checks run them.
3. If it touches the site, Android or Apple, add the label for its longer check. A label starts it once. After new commits, remove it and add it again.
4. Read the tests first. Would they fail without the change? Then read the code.
5. If a decision is unclear, ask the author what would break if they changed it. Pause the review until they can explain it.
6. Merge with a title that says what changes. Add a text of your own if the title is not enough.

One round of corrections is normal. If the second one is still far off, close it and say what is missing.

If the same mistake keeps coming up, capture it in a test or a short instruction in the nearest `AGENTS.md`.

To allow a change that adds more than 400 lines, add `large change` and run the failed job again. The limit does not apply to branches in this repository.

## Coverage

Three things look at which lines the tests run:

- `check` fails if the tests run less of a Rust crate than [coverage.txt](../script/coverage.txt) says. [How much the tests run](testing.md#how-much-the-tests-run) has the rest.
- The check of Android does the same for each Kotlin module, with [another list](../packages/xvp-android/coverage.txt). It runs only with the label `check android`.
- [Codecov](https://app.codecov.io/gh/xvpfoundation/xvp) fails if the tests run fewer than 95 % of the lines that a pull request changes, in those crates, in the web files that a unit test loads and, after the check of Android, in Kotlin. It is not required for a merge. If a pull request changes such lines, Codecov writes one comment and keeps it up to date. Look at the lines that it names, and decide.

Codecov is free for this. Comparing the whole project, flags and components need a paid plan, so [its settings](../.github/codecov.yml) use none of them. It needs no token, because the organization allows public repositories to upload without one. The badge in the README changes when `main` tests everything, which happens at least with each release.

## What GitHub Actions costs

Nothing, as long as this repository is public and uses the [standard machines](https://docs.github.com/en/actions/reference/runners/github-hosted-runners), Macs included. This keeps it so:

- Never use a larger machine, with `-large`, `-xlarge` or a name of your own in `runs-on`. Those [cost money](https://docs.github.com/en/billing/concepts/product-billing/github-actions) in public repositories too.
- In a private repository, each minute counts, and a Mac costs many times as much as Linux. Do not run these workflows in a private copy.
- In the billing settings of the organization, keep a low budget for Actions that stops usage. Then a mistake ends in a failed job and not in a bill.

What is short is the queue. The free plan runs 20 jobs at once, and five on Macs. So the workflows spare it:

| Rule                                                                                                 | Where                                                 |
| ---------------------------------------------------------------------------------------------------- | ----------------------------------------------------- |
| Drafts run nothing                                                                                   | [`check.yml`](../.github/workflows/check.yml)         |
| A pull request gets one Linux job. A change to a guide checks links and formatting, and nothing else | [`check.yml`](../.github/workflows/check.yml)         |
| Rust tests only the crates that changed and those that build on them                                 | [`affected.mjs`](../script/affected.mjs)              |
| What passed is not tested again in a pull request until a file that matters to it changes            | [`check.yml`](../.github/workflows/check.yml)         |
| After a merge, main tests nothing if the pull request passed with the same files                     | [`check.yml`](../.github/workflows/check.yml)         |
| New commits stop the run of the older ones                                                           | [`check.yml`](../.github/workflows/check.yml)         |
| A change that is too large fails before anything is built                                            | [`size.mjs`](../script/size.mjs)                      |
| The site, Android and Apple are checked when a maintainer says so                                    | [`platforms.yml`](../.github/workflows/platforms.yml) |
| First pull requests wait for approval                                                                | Settings > Actions > General                          |
| Two open pull requests for each person                                                               | Settings > Interaction limits                         |

Use `pull_request` and never `pull_request_target`. The first runs the code of strangers without secrets and without the right to write.

If it gets too much, **Settings > Interaction limits** can pause pull requests from new people for a while.
