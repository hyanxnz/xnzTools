# 0006 MIT license

**Context.** The project wants contributors, and the author plans sibling apps (xnzPulse, xnzRewind) that will share code.

**Options.** GPL-3.0 would oblige forks to stay open, and would allow linking GPL libraries such as libimagequant. MIT is what comparable projects (PowerToys, DevToys) use and lets the core crates be reused anywhere.

**Decision.** MIT for code. The xnz name and logo are not covered, which is what actually protects users from adware-laden repackages. GPL libraries are therefore not linked: PNG quantization uses `quantette` instead of libimagequant.

**Note for the maintainer.** This is the one decision that hardens on publication: versions released under MIT stay MIT forever. Before the first public release, moving to GPL-3.0 only takes replacing `LICENSE`.
