# Dotfiles

## Commit author

Commits that land on `main` must have `Tejas Sanap <email@whereistejas.xyz>` as both
author and committer, and must not mention the employer anywhere.

The local `local: work identity and notes (do not push)` commit switches the jj
`user.email` to the work address, so any commit created *or rewritten* while the working
copy sits on top of it gets the wrong author or committer. Run jj commands that create or
rewrite commits with `JJ_USER="Tejas Sanap" JJ_EMAIL=email@whereistejas.xyz`. Before
pushing, check with:

```bash
jj log -r 'main..@' -T 'author.email() ++ " " ++ committer.email() ++ " " ++ description.first_line() ++ "\n"' --no-graph
```

Fix a wrong author or committer on everything above the local commit with:

```bash
JJ_USER="Tejas Sanap" JJ_EMAIL=email@whereistejas.xyz jj metaedit --update-author --force-rewrite -r '<local-commit>..@'
```

## Editing history

Never check out an older commit in this folder (`jj edit`, `jj new <old>`). `~/.config`
and `~/.pi` point here, so the live jj, Neovim and pi config turn into that commit's, and
jj loses the signing key. The ignores for work files live only in the local commit, so a
snapshot below it commits those files, tokens included. Rewrite older commits in a dnd
workspace (a goblin spawned with `write: true`), with this folder's working copy empty.
