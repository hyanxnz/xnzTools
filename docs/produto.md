# Produto

## Em uma frase

Solte um arquivo, cole um texto ou digite o que precisa; o xnzTools resolve no seu computador, sem enviar nada para lugar nenhum.

## Para quem

| Pessoa | Situação típica | O que precisa sentir |
|---|---|---|
| Uso geral | "O site só aceita PDF de até 5 MB" | Achou em segundos, não precisou entender de formatos |
| Estudante | Juntar trabalhos, extrair texto de foto | Sem cadastro, sem marca-d'água |
| Dev | JSON, JWT, regex, hashes, CNPJ de teste | Mais rápido que abrir um site; teclado do início ao fim |
| Designer / criador | 200 fotos para web, figurinha, miniatura | Controle fino e lote confiável |
| TI / avançado | Repetir a mesma sequência toda semana | Workflow salvo e CLI |

## Princípios de decisão

1. **Uma ferramenta por intenção.** "Converter" e "comprimir" imagem compartilham motor, mas são intenções diferentes. "PNG para JPG" e "JPG para PNG" não são duas ferramentas.
2. **O original é intocável por padrão.** Substituir exige escolha explícita e manda o original para a Lixeira.
3. **Rede só com clique.** Nenhuma ferramenta acessa a internet sem que a tela diga para onde vai.
4. **Uma definição, todas as superfícies.** Tela, CLI, workflow e Smart Drop nascem da mesma declaração em Rust.
5. **Erro diz o que houve e o que fazer.**

## Escopo da linha 0.x

Inclui: ferramentas de imagem, vídeo, áudio, PDF, arquivos, desenvolvimento, texto, design, rede/sistema e utilidades; Smart Drop; busca universal e lançador global; lote; workflows; presets; histórico; CLI; versão portátil.

Fora por enquanto (com motivo): edição visual de vídeo em linha do tempo (é outro produto), sincronização em nuvem (contra os princípios), loja de extensões com código de terceiros (exige sandbox WASM; ver roadmap).

## Metas mensuráveis

Medidas em build de release. Resultados reais em [qualidade.md](qualidade.md).

| Meta | Alvo |
|---|---|
| Janela utilizável após iniciar (WebView2 já aquecido) | ≤ 1.000 ms |
| Memória privada em repouso, app + WebView2 | ≤ 220 MB |
| Instalador | ≤ 30 MB |
| JavaScript inicial (gzip) | ≤ 180 kB |
| Busca no catálogo, por tecla | ≤ 5 ms |
| Cancelamento de lote | ≤ 500 ms para itens curtos |
| Falha de um arquivo no lote | não interrompe os demais |
| Contraste de texto | ≥ 4,5:1 nos dois temas |

## Critérios de aceitação de uma ferramenta

Uma ferramenta só entra no catálogo quando:

- [ ] executa de verdade, com teste automatizado que verifica o **conteúdo** do resultado, e não apenas que o arquivo existe;
- [ ] tem teste de entrada inválida (vazia, corrompida ou de outro tipo) com erro tipado;
- [ ] tem nome, descrição, sinônimos e rótulos em pt-BR e en (um teste do registro garante);
- [ ] funciona só com teclado;
- [ ] não deixa arquivo parcial no destino ao falhar ou ser cancelada;
- [ ] se usa rede ou componente opcional, declara isso no registro.
