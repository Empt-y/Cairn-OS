Read docs/DESIGN.md (the rules come from the owner), docs/DECISIONS.md and
docs/STATUS.md before changing anything.

- Run ./build.sh and then python3 tests/run.py before saying that something works.
- Run python3 tests/no_c.py after adding a crate or changing the build.
- Record decisions in docs/DECISIONS.md, and update docs/STATUS.md at the end.
- Ask the owner before adding a third-party crate that isn't for cryptography, or a new `unsafe` crate.
