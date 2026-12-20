# GitHub branch protection

Without a ruleset, any token with `repo` scope (the `gh` login on every machine)
can push to the default branch or rewrite history. GitHub's free plan doesn't
enforce rulesets on private repos.

## To do
- [ ] GitHub Pro on the personal account → rulesets for private repos
- [ ] GitHub Team (or make rules org-wide) for each organization
- [ ] Ruleset on each default branch: block force pushes, block deletion, require signed commits
- [ ] Where a second person exists: require a PR with 1 approval (you can't approve your own PR)
- [ ] Machines refuse to run repo code unless commits are signed by your key. This works on any plan.
