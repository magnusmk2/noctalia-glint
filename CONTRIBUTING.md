# Contributing

Bug reports and focused improvements are welcome. Include your compositor,
Noctalia version, Glint version and a concise reproduction. Remove keys, IP
addresses and private paths you do not want to publish.

Development happens in a rootless podman container; nothing is installed on the
host:

```sh
podman build -t glint-dev -f dev/Containerfile dev
dev/run.sh cargo clippy --all-targets -- -D warnings
dev/run.sh cargo test
dev/run.sh sh noctalia/glint/tests/run.sh   # plugin unit + behaviour tests
tests/e2e.sh                                # end to end against a fake bridge (see its header)
```

Please keep changes to these rules:

1. Never send continuous updates over REST; streaming uses the Entertainment API only.
2. Never take an Entertainment area another app is streaming to.
3. Keep the plugin's callbacks cheap (parse in callbacks, render on ticks).
4. Keep every user-visible string in `translations/en.json`.

By submitting a contribution, you agree that it may be distributed under the
MIT License in this repository.
