# Distribuição

| Artefato | Conteúdo |
|---|---|
| `xnzTools_<versão>_x64-setup.exe` | Instalador NSIS por usuário, sem exigir administrador |
| `xnzTools_<versão>_x64-portable.zip` | Executável + `portable.txt`; os dados ficam em `data\` ao lado |
| `xnz_<versão>_x64.zip` | CLI isolada |
| `SHA256SUMS.txt` | Hashes de todos os artefatos |

`scripts/release.ps1` gera tudo localmente; o workflow `release.yml` faz o mesmo no GitHub quando uma tag `v*` é criada, como **rascunho**.

## Componentes opcionais

O FFmpeg não vai no instalador (a versão reduzida tem 119 MB compactados). O aplicativo usa, nesta ordem: o componente instalado por ele, depois o `ffmpeg` do PATH. Se não houver nenhum, as ferramentas de mídia oferecem a instalação com um clique, mostrando origem, tamanho e licença.

## Assinatura

Sem certificado, o SmartScreen avisa no primeiro uso. Caminhos para resolver, ambos dependentes do mantenedor: Azure Trusted Signing ou SignPath Foundation (gratuito para projetos open-source aprovados). O pacote esparso do menu do Windows 11 depende do mesmo certificado.

## Checklist de release

1. `CHANGELOG.md` com a versão e a data.
2. `scripts/check.ps1` sem falhas.
3. `scripts/release.ps1`, instalar em máquina limpa, abrir, desinstalar.
4. Tag `vX.Y.Z`; o GitHub compila e deixa um rascunho com o texto do `CHANGELOG.md`. Se for publicar arquivos compilados no próprio computador, compile em uma pasta fora de `C:\Users`, como `C:\xnz-build` (clone do projeto mais a pasta `.toolchain`): o compilador grava o caminho dentro dos programas, e em `C:\Users\<nome>` o nome vai junto.
