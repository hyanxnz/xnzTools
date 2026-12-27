<p align="center"><img src="docs/images/mark.svg" width="72" alt=""></p>
<h1 align="center">xnzTools</h1>
<p align="center">Mais de 150 ferramentas para arquivos, imagens, vídeo, áudio, PDF, texto e código. Em um só aplicativo para Windows, que funciona sem internet.</p>
<h3 align="center"><a href="https://github.com/hyanxnz/xnzTools/releases/latest">⬇ Baixar para Windows</a></h3>
<p align="center"><a href="README.md">English</a></p>

![Comprimindo fotos, com o original e o resultado lado a lado](docs/images/compress.pt-BR.png)

Gratuito e de código aberto. Sem conta, sem anúncios, sem telemetria, sem envio de arquivos.

## O que muda

- **Solte primeiro, decida depois.** Solte arquivos em qualquer lugar e o aplicativo sugere o que combina com eles: uma foto acima de 1 MB, um HEIC de iPhone, duas pastas para comparar.
- **Busque com as suas palavras.** `foto menor`, `15% de 200`, `10 km em milhas`, `mp4 para mp3`. Um atalho global (`Alt+Shift+Space`) abre a busca sobre qualquer programa.
- **Fluxos.** Encadeie ferramentas e rode em milhares de arquivos: redimensionar, remover metadados, converter para WebP, manter abaixo de 1 MB, salvar em uma pasta. Sem programar.
- **Seus originais ficam seguros.** O resultado é um arquivo novo, entregue só quando está completo. Substituir um original manda o antigo para a lixeira, e trabalhos concluídos podem ser desfeitos.
- **Em todo lugar.** As mesmas ferramentas no aplicativo, no botão direito do Explorador, em "Enviar para" e na linha de comando `xnz`.

![Um fluxo sobre 100 fotos](docs/images/workflow.pt-BR.png)

A lista completa está no [catálogo](docs/catalogo.md).

## Instalar

Baixe na [versão mais recente](https://github.com/hyanxnz/xnzTools/releases/latest), em *Assets*.

| Arquivo | Para quem |
|---|---|
| `xnzTools_x.y.z_x64-setup.exe` | Instala para o usuário atual, sem administrador |
| `xnzTools_x.y.z_x64-portable.zip` | Roda de qualquer pasta e guarda os dados nela |
| `xnz_x.y.z_x64.zip` | Só a linha de comando |

Windows 10 ou 11, 64 bits. As versões ainda não têm assinatura digital, então o SmartScreen pode avisar na primeira vez; compare o arquivo com `SHA256SUMS.txt`.

As ferramentas de vídeo e a maioria das de áudio precisam do [FFmpeg](https://ffmpeg.org). O aplicativo usa o que você já tem ou oferece o download, mostrando antes tamanho, origem e licença.

## Linha de comando

```
xnz search comprimir
xnz info image.compress
xnz run image.compress -p mode=max_size -p max_size=1MB -o saida *.jpg
xnz text dev.json -p mode=minify < dados.json
xnz workflow run web_images fotos -o site
```

Códigos de saída: 0 concluído, 1 algo falhou, 2 uso incorreto, 130 cancelado. `--json` imprime um resumo para scripts.

## Privacidade

Tudo roda no seu computador. O aplicativo só acessa a internet quando você usa uma ferramenta de rede ou instala o FFmpeg, e essas telas dizem para onde vão. O histórico guarda nomes e opções, nunca conteúdo ou senhas, e pode ser desligado. Detalhes em [segurança e privacidade](docs/seguranca-privacidade.md).

## Compilar

Precisa de [Rust](https://rustup.rs), [Node](https://nodejs.org) 22+, [NASM](https://www.nasm.us) e das ferramentas C++ do Visual Studio.

```
cd apps/desktop
npm ci
npm run tauri dev      # abrir
npm run tauri build    # instalador em target/release/bundle
```

Núcleo em Rust, janela em [Tauri](https://tauri.app), interface em React. Para contribuir, veja [CONTRIBUTING.md](CONTRIBUTING.md) (em inglês).

## Licença

[MIT](LICENSE). Feito por hyanxnz.
