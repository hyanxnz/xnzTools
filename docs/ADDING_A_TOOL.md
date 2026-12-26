# Adding a tool

Most tools need **no UI code**: declare it, implement it, name it, test it.

## 1. Declare and implement

In the domain crate (`crates/image`, `crates/text`, ...):

```rust
pub fn register(r: &mut Registry) {
    r.each(
        ToolSpec::each("image.grayscale", Category::Image, &[FileKind::Image], Produces::Same)
            .suffix("-gray")
            .live_preview()
            .params(vec![Param::int("strength", 0, 100, 100).unit("%")]),
        grayscale,
    );
}

fn grayscale(ctx: &Ctx, input: &Path, p: &Params) -> Result<Outcome> {
    let img = decode(ctx, input)?;              // reserves memory, enforces limits
    let out = ctx.output(&ext_of(input));        // staging path; delivered only on success
    encode(&apply(img, p.f32("strength") / 100.0), &out)?;
    Ok(Outcome::file(out))
}
```

Rules that reviews enforce:

- Write only to `ctx.output*` paths or `ctx.temp()`. Never modify the input.
- In loops, call `ctx.step(i, total)?`: it reports progress and honors cancellation.
- Return typed errors (`Error::corrupt`, `Error::unsupported`, `Error::param`, ...). No `unwrap()` on anything derived from user input.
- Treat every file as hostile: bound allocations, recursion and output size.
- Network access requires `.network()`.
- Text tools report syntax problems as `TextOut { diagnostics }`, not as `Err`.

Parameter kinds: `bool`, `int`, `float`, `text`, `multiline`, `select`, `color`, `size`, `file`, `time`, `pages`, `password`; modifiers `.unit()`, `.when()`, `.when_on()`, `.advanced()`, `.required()`.

## 2. Name it, in both languages

`locales/en/<domain>.json` and `locales/pt-BR/<domain>.json`, flat keys:

| Key | Required | Example |
|---|---|---|
| `<tool>.name` | yes | `"Grayscale"` (sentence case, no "tool" or "converter" filler) |
| `<tool>.desc` | yes | one sentence, says what you get |
| `<tool>.keywords` | yes | comma-separated synonyms people would type, including the other language's jargon |
| `<tool>.p.<param>` | yes, unless `p.<param>` exists in `common.json` | `"Strength"` |
| `<tool>.h.<param>` | no | short hint under the control |
| `<tool>.o.<param>.<option>` | yes, unless `o.<option>` exists in `common.json` | select option label |
| `note.<code>`, `fact.<key>` | if used | `"Already smaller than the target"` |

## 3. Test it

Check the **content** of the result (decode it, compare pixels, parse it), plus one hostile input. Generate fixtures in the test instead of committing binaries.

```
cargo test -p xnz-image
```

## 4. Regenerate the catalog

```
cargo run -p xnz-cli -- --lang pt catalog --markdown > docs/catalogo.md
```

Need a dedicated screen? Register with `.own_screen()` or `Registry::ui`, and add `apps/desktop/src/tools/<tool-id>.tsx`; see the existing ones for the pattern.
