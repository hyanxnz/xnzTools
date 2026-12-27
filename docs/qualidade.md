# Qualidade

Números de 26/12/2026, versão 0.1.0 em build de release, em um único computador: Windows 11 Pro, Ryzen 5 5600, 32 GB de memória, SSD. Outros computadores darão outros números.

## Metas e resultados

| Meta | Alvo | Medido | |
|---|---|---|---|
| Janela visível após iniciar | ≤ 1.000 ms | 455 ms (mediana de 7; pior 468) | cumprida |
| Primeira abertura, perfil novo | sem alvo | 525 e 1.436 ms em duas medições | |
| Memória privada em repouso, app + WebView2 | ≤ 220 MB | 219, 223 e 236 MB (o último na versão final) | **não cumprida** |
| Processador em repouso | sem alvo | 0,00% de um núcleo | |
| Instalador | ≤ 30 MB | 18 MB | cumprida |
| JavaScript inicial (gzip) | ≤ 180 kB | 211 kB | **não cumprida** |
| Busca no catálogo, por tecla | ≤ 5 ms | 0,9 ms (mediana; pior 2,4) | cumprida |
| Cancelar um lote de fotos de 2,3 MB | ≤ 500 ms | 499, 518, 348 e 503 ms | **no limite**: 2 de 4 passaram do alvo |
| Um arquivo ruim não para o lote | sempre | coberto por teste | cumprida |
| Contraste de texto | ≥ 4,5:1 | coberto por teste nos dois temas | cumprida |

Sobre as não cumpridas: em uma medição por processo, o processo gráfico do WebView2 usou 106 MB e o núcleo em Rust, 45 MB. No JavaScript, os maiores blocos são a base da interface (86 kB), os textos do idioma (41 kB) e os ícones (34 kB).

Lotes reais: comprimir 100 fotos (228 MB) para menos de 1 MB cada levou 26 s na versão de release.

## Testes automáticos

`scripts/check.ps1` executa tudo: 516 testes em Rust (3 ignorados: um benchmark, um processo auxiliar e um que exige placa de vídeo e clipe longo) e 81 da interface, além de formato, análise estática, tipos, licenças e catálogo atualizado. Destaques:

- `crates/engine/tests/hostile.rs`: ferramentas que processam arquivos, contra arquivos vazios, cortados e com cabeçalho mentiroso. Nenhuma pode cair, travar, alterar a entrada ou deixar restos. Cada arquivo é passado sozinho sempre que a ferramenta permite, e pedir 2 GB ou mais de uma vez conta como falha em qualquer computador.
- `crates/engine/tests/history.rs`: senhas não chegam ao disco.
- `crates/core/tests/engine.rs`: cancelamento, conflitos de nome, pânico em um item, limpeza antes do aviso de término.

## Conferido no programa final

| O quê | Como | Resultado |
|---|---|---|
| Instalar, abrir e desinstalar | instalação silenciosa em pasta isolada | nada fica para trás; configurações só saem quando pedido |
| Desinstalar com o menu do botão direito ligado | entradas criadas pelo teste no formato que o aplicativo usa | remove as próprias, preserva as de uma cópia portátil |
| Portátil | pasta com acento | dados ficam em `data\` ao lado |
| Linha de comando | pacote extraído | comprime uma foto de verdade |
| Silêncio na rede | `scripts/offline.ps1`, 30 s | nenhuma conexão externa |

Esses testes rodaram dentro de um ambiente que isola o registro e as pastas do usuário. Instalar, abrir, baixar o FFmpeg, comprimir um vídeo e desinstalar (com e sem apagar os dados) foram repetidos na Área Restrita, um Windows 11 zerado, em 26 e 27/12/2026. O mantenedor confirmou em uso normal: menu do botão direito, "Enviar para", atalho global, gravação do microfone e do som do computador, e substituir o original seguido de desfazer. Falta o Windows 10.

## Defeitos encontrados nesta revisão

- O aviso de término saía antes de a pasta temporária ser apagada.
- Um fluxo que não conseguisse criar sua pasta temporária ficava aberto para sempre.
- O WebView2 contatava a Microsoft ao abrir.
- Desinstalar deixava o menu do botão direito e, mesmo quando pedido, as configurações.

- A linha de comando não abria em um Windows sem o Visual C++.
- "Desfazer" não achava o original na Lixeira quando o arquivo era aberto por um caminho abreviado (`RUNNER~1`).
- A prévia do vídeo ficava vazia logo após instalar o FFmpeg.
- Uma imagem falsa que se dizia gigante (65535 × 65535) fazia "Imagens para PDF" e as ferramentas de animação pedirem 17 GB de memória, e o aplicativo fechava onde ela não coubesse. Achado pelo CI, por acaso; a etiqueta `v0.1.0` de 26/12/2026 (`82ee44c`) ainda tem esse defeito.
- Ao juntar vários arquivos, o erro de um deles aparecia na linha do primeiro e os outros ficavam "Na fila". Achado ao usar o aplicativo instalado.

Todos corrigidos. O segundo e o da prévia não têm teste automático; o da prévia foi conferido na Área Restrita.
