# Estado atual

Atualizado em 26/12/2026. Este é o ponto de retomada: leia antes de continuar.

Legenda: **testado** (testes automáticos passam), **verifica tipos** (só o compilador), **escrito** (nunca compilado), **pendente**.

| Parte | Estado |
|---|---|
| `crates/core` | testado: 11 testes unitários e 12 de integração |
| `crates/{image,pdf,media,files,text,system}` | em construção; ainda não revisados nem integrados |
| `crates/engine` | escrito; depende dos crates acima |
| `crates/cli` | pendente |
| Interface: base, bancadas, busca, cálculo, cores | testado: 50 testes de lógica; telas nunca renderizadas |
| Interface: shell, configurações, fluxos, atividade | verifica tipos |
| `src-tauri` | pendente (dependências já compilam) |
| Telas dedicadas (`apps/desktop/src/tools`) | pendente |
| Validação visual, instalador, CI, README | pendente |

## Próximas ações
1. Revisar, testar e integrar os crates de domínio; criar `locales/*/{catalog,guides}.json` exigidos pelo engine.
2. Escrever o backend Tauri (comandos em `apps/desktop/src/lib/ipc.ts`), abrir o app e tirar capturas.
3. Telas dedicadas, CLI, OCR combinado (`image.ocr`, `pdf.ocr`).
4. Refino visual, benchmarks, instalador, versão portátil, CI, documentação pública.

## Problemas conhecidos
- `cargo build -p tauri-build` isolado faz o cargo entrar em pânico (bug do cargo); compile pelo pacote `xnz-desktop`.
- O menu moderno do Windows 11 exige pacote assinado; ficou para a 0.2. O menu clássico cobre a 0.1.
