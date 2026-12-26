# Pesquisa de mercado e tecnologia

Consulta feita em 26/12/2026. Itens marcados com ◐ vêm de fontes secundárias e devem ser reconferidos antes de virar argumento público.

## Concorrentes

| Projeto | Ponto forte | Onde deixa espaço |
|---|---|---|
| **PowerToys** (MIT) | Integração profunda com o Windows, Command Palette | Conjunto de utilitários independentes, não ferramentas de arquivo; memória em repouso é queixa recorrente, a ponto de ganhar um modo de baixa memória ([Windows Latest](https://www.windowslatest.com/2026/05/22/microsofts-powertoys-is-getting-a-low-memory-mode-that-kills-idle-utilities-hogging-windows-11-ram/)) |
| **DevToys** (MIT) | ~30 ferramentas de texto/dev, detecção pela área de transferência, extensões, CLI | Quase nada de arquivos, mídia ou PDF; sem lote nem encadeamento ([anúncio 2.0](https://devtoys.app/blog/announcing-devtoys-2.0-preview)) |
| **File Converter** (GPL-3) | Conversão pelo botão direito, sem abrir janela | No Windows 11 só aparece em "Mostrar mais opções" ([issue 211](https://www.goodfirstissue.org/ja/Tichau/FileConverter/issues/211)); só conversão |
| **HandBrake / Shutter Encoder** | Profundidade em vídeo | Curva de aprendizado; um assunto só |
| **PDF24 Creator** (gratuito, fechado) | Suíte PDF completa e offline | Só Windows, código fechado, interface datada ([site](https://tools.pdf24.org/en/creator)) |
| **Stirling PDF** | Código aberto, amplo | Nasceu como servidor web; pesado para uso casual no desktop ◐ |
| **CyberChef** | Encadeia operações ("receitas") | Só dados/texto, sem arquivos em lote, interface intimidadora |
| **Sites "conversor online"** | Zero instalação | Exigem upload, têm anúncios, limites e assinatura |

## O que concluímos

1. **Ninguém junta arquivo + texto + encadeamento.** CyberChef encadeia texto; File Converter transforma arquivos; nenhum faz "redimensionar → limpar metadados → WebP até 1 MB → pasta X" sem programar.
2. **O atrito está antes da ferramenta:** saber qual abrir. Daí Smart Drop e busca por intenção serem a porta de entrada, e não um menu de categorias.
3. **Limites de plataforma mudam e os guias ficam velhos.** O Discord subiu o limite gratuito de 10 para 20 MB em 13/08/2026, e boa parte dos guias ainda diz 10. Todo preset nosso carrega fonte e data de verificação, e a interface mostra as duas.
4. **Memória em repouso é critério de permanência** para quem deixa um utilitário instalado.

## Requisitos de plataforma verificados

| Destino | Requisito | Fonte |
|---|---|---|
| GitHub, anexos | Imagem/GIF 10 MB; vídeo 10 MB (100 MB em plano pago); outros 25 MB | [GitHub Docs](https://docs.github.com/en/get-started/writing-on-github/working-with-advanced-formatting/attaching-files) |
| GitHub, social preview | PNG/JPG/GIF abaixo de 1 MB; ideal 1280×640 | [GitHub Docs](https://docs.github.com/en/repositories/managing-your-repositorys-settings-and-features/customizing-your-repository/customizing-your-repositorys-social-media-preview) |
| Discord, envio gratuito | 20 MB desde 13/08/2026 | [Dexerto](https://www.dexerto.com/entertainment/discord-raises-free-upload-limit-to-20mb-after-lowering-it-two-years-ago-3398251/) ◐ |
| Discord, emoji | 128×128, até 256 KiB | [Discord Developer Docs](https://github.com/discord/discord-api-docs/blob/main/developers/resources/emoji.mdx) |
| Discord, figurinha | 320×320, até 512 KiB, PNG/APNG/GIF/Lottie | [Discord Developer Docs](https://github.com/discord/discord-api-docs/blob/main/developers/resources/sticker.mdx) |
| WhatsApp, figurinha | WebP 512×512, até 100 KB (animada 500 KB) | [WhatsApp/stickers](https://github.com/WhatsApp/stickers/blob/main/Android/README.md) |
| WhatsApp, vídeo | 100 MB/720p em conexão rápida; 64 MB/480p em lenta | [Central de Ajuda](https://faq.whatsapp.com/823886715479103/) |
| Telegram, figurinha | Um lado com exatos 512 px; emoji 100×100 | [core.telegram.org](https://core.telegram.org/stickers) |
| YouTube, miniatura | 1280×720, até 2 MB, JPG/GIF/PNG | [Ajuda do YouTube](https://support.google.com/youtube/answer/72431) |
| Instagram, feed | Largura até 1080; proporção entre 1,91:1 e 4:5 | [Central de Ajuda](https://help.instagram.com/1631821640426723) |

O formato 3:4 do Instagram aparece em guias de terceiros, mas não na página oficial. Fica fora até haver fonte oficial.

## Tecnologia

- **Interface:** Tauri 2 usa o WebView2 já presente no Windows; Electron embute um Chromium por aplicativo. Alternativas nativas em Rust: Slint tem licença GPL ou comercial/royalty-free com condições; egui não alcança o padrão tipográfico e de acessibilidade exigido. Ver [ADR 0001](adr/0001-stack.md).
- **PDF:** `lopdf` (estrutura, AES-256) + `hayro` (renderização em Rust puro, suíte de regressão com 1.500+ PDFs). Dispensa distribuir a DLL do PDFium. Ver [ADR 0004](adr/0004-pdf.md).
- **FFmpeg:** LGPL por padrão, GPL quando inclui x264/x265 ([ffmpeg.org/legal](https://www.ffmpeg.org/legal.html)). Rodamos como processo separado e componente opcional. Ver [ADR 0003](adr/0003-ffmpeg.md).
- **Remoção de fundo:** U²-Net é Apache-2.0 e BiRefNet é MIT; RMBG-2.0 é CC BY-NC e foi descartado.
- **Menu do Windows 11:** aparecer no menu novo exige identidade de pacote (pacote esparso) com `IExplorerCommand`, e na prática certificado de assinatura ([Microsoft Learn](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/integrate-packaged-app-with-file-explorer)). Começamos com menu clássico + "Enviar para"; o menu novo depende do certificado.
