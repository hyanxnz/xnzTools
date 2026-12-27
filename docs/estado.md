# Estado atual

Atualizado em 27/12/2026. Este é o ponto de retomada: leia antes de continuar.

Legenda: **testado** (testes automáticos passam), **usado** (também aberto e usado no aplicativo real), **só escrito** (compila, nunca exercitado de verdade), **pendente**.

## O que existe

| Parte | Estado |
|---|---|
| Motor (`crates/core`), registro, histórico, presets, fluxos (`crates/engine`) | testado e usado |
| 153 ferramentas em `crates/{image,media,pdf,files,text,system}` | testadas uma a uma; lista em [catalogo.md](catalogo.md) |
| Interface, telas próprias, busca, Smart Drop, fluxos, atividade, configurações | usado; todas as 153 telas abertas em pt-BR e en, em 1180×760 e 720×500, sem erro |
| Lançador (`Alt+Shift+Space`, ou `xnzTools.exe --search`) | usado, inclusive o atalho (mantenedor, 26/12/2026) |
| Menu do botão direito e "Enviar para" no Explorador | usado pelo mantenedor em 26/12/2026 |
| Vários arquivos vindos do Explorador ao mesmo tempo | usado: 15 processos simultâneos viram uma única lista |
| Linha de comando `xnz` | testado e usado |
| Gravação do microfone e do som do computador; substituir o original e desfazer | usado pelo mantenedor em 26/12/2026 |
| Exemplo das 100 imagens (redimensionar, limpar, WebP, menos de 1 MB, pasta) | usado: todas abaixo de 1 MB |
| OCR de imagem e de PDF em português | usado: texto de amostra reconhecido sem erro |
| Instalador, versão portátil, pacote da linha de comando | usados; o instalador e a linha de comando também em um Windows 11 zerado (Área Restrita) |
| Instalação do FFmpeg pelo aplicativo | usada em um Windows 11 zerado, da tela de aviso ao vídeo comprimido |
| Nenhuma conexão ao abrir | conferido com `scripts/offline.ps1` |
| CI no GitHub (repositório privado `hyanxnz/xnzTools`) | executado e aprovado |

## Só escrito: precisa de uma pessoa ou de autorização

- **Sobrescrever** um arquivo que já existe na pasta de destino (o antigo vai para a Lixeira).
- **Aceleração por GPU** Intel e AMD (só NVIDIA disponível aqui).
- HEIC, AVIF, JPEG XL e RAW dependem dos codecs do Windows; a cobertura varia por computador.
- Instalar no Windows 10.

## Problemas conhecidos

- Memória em repouso (até 236 MB, alvo 220) e JavaScript inicial (211 kB, alvo 180) acima da meta.
- `video.subtitles` ao extrair gera `.srt`, mas declara "mesmo tipo da entrada": não encadeia em fluxos.
- Marca d'água e numeração de PDF aceitam só caracteres latinos.
- RAR não é suportado (licença do descompactador).
- Mensagens técnicas de erro das ferramentas de texto (linha e coluna) saem em inglês.
- `cargo build -p tauri-build` isolado faz o cargo entrar em pânico; compile pelo pacote `xnz-desktop`.
- O menu moderno do Windows 11 exige pacote assinado; ficou para a 0.2.

## Próximas ações

1. Itens de "Só escrito", com o mantenedor.
2. Decidir sobre certificado de assinatura (sem ele, o Windows avisa no primeiro uso).
3. Publicar: o rascunho `v0.1.0` de 26/12/2026 saiu de `82ee44c`, antes da correção de memória. Os arquivos corretos foram compilados em 27/12/2026 a partir do commit "Blame the right file when joining several", em `C:\xnz-build`, conferidos na Área Restrita e copiados para `artifacts\`. Falta trocar os do rascunho e mover a etiqueta para esse commit.
4. Roadmap da 0.2: menu do Windows 11, remoção de fundo local, pasta monitorada.

## Como verificar

- Tudo que o CI roda: `.\scripts\check.ps1`
- Artefatos em `artifacts\`: `.\scripts\release.ps1`
- Desempenho: `.\scripts\measure.ps1`
- Silêncio na rede: `.\scripts\offline.ps1`
- Aplicativo real por script: `apps/desktop/tests/drive.mjs`
