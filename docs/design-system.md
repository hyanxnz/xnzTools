# Design system

## Ideia central

O xnzTools é uma **bancada**. A superfície onde você solta um arquivo é uma *base de corte*: quadriculada, com réguas nas bordas. Ela aparece vazia na tela inicial, recebe o arquivo na ferramenta, e suas réguas passam a medir a imagem em pixels reais. É o único elemento expressivo da interface; todo o resto fica quieto.

O que decorre disso:

- **Laranja significa "ação ou resultado".** Botão principal, foco, progresso, seleção, e a barra que mostra quanto o arquivo encolheu. Nunca decoração.
- **Linhas, não cartões.** Regiões se separam por fios de 1 px e alinhamento. Só o que flutua (menu, diálogo) tem sombra.
- **Densidade de ferramenta profissional.** Texto de 13 px, linhas de 30 px, números alinhados em fonte mono.
- **Nenhum texto promocional.** Rótulos nomeiam o que o usuário controla; botões dizem o que vai acontecer ("Comprimir 38 arquivos").

## Marca

O **x** é formado por duas divisas que se encontram: `>` + `<`. Entrada e saída, antes e depois. É a marca-mãe do ecossistema xnz; cada aplicativo da família mantém a construção e muda a cor do bloco (Tools: laranja; Pulse e Rewind a definir). Arquivo: `apps/desktop/src/assets/mark.svg`.

## Tipografia

| Uso | Fonte | Por quê |
|---|---|---|
| Interface | Schibsted Grotesk (OFL) | Comparada lado a lado com Archivo, Instrument Sans e Segoe UI Variable a 13 px: foi a única a distinguir claramente `1 l I` e `0 O`, o que importa em nomes de arquivo |
| Dados e código | Commit Mono (OFL) | Neutra, zero cortado, boa em 12 px |

Escala: 11 / 12 / **13** / 15 / 18 / 24 px. Pesos 400, 500, 650. Sem caixa-alta decorativa.

## Cor

Definida em OKLCH em `src/ui/tokens.css`. Um teste (`src/lib/lib.test.ts`) calcula o contraste real de cada par texto/fundo nos dois temas e falha abaixo de 4,5:1.

- Neutros quase puros, com um traço quente que evita que o laranja pareça colado por cima.
- Sobre laranja, o texto é **escuro** (≈ 7:1). Branco sobre laranja não passa em contraste.
- Laranja como texto usa um tom próprio por tema (`--accent-text`).
- Erro é carmim (matiz 15), afastado do laranja (50), e sempre acompanhado de ícone. Nenhum estado depende só de cor.

## Espaço e forma

Base de 4 px. Controles de 30 px, linhas de lista de 30–44 px. Raio 4 px em controles, 8 px no que flutua, 0 em painéis.

## Movimento

120 ms para estados, 180 ms para o que entra na tela, sem mola. Só `opacity` e `transform`. Com `prefers-reduced-motion`, nada se move. Nenhuma animação bloqueia a digitação ou a próxima ação.

## Padrões de interação

- **Busca** no centro da barra de título, `Ctrl+K`. Encontra ferramentas, comandos, fluxos e responde direto (contas, unidades, cores).
- **Tela de arquivos**: arquivos e prévia à esquerda, opções à direita, destino e ação embaixo. `Ctrl+Enter` executa.
- **Tela de texto**: opções no topo, entrada e saída lado a lado, resultado a cada tecla.
- **Estado preservado**: trocar de ferramenta não perde arquivos, texto nem opções.
- **Confirmação** só para o que não tem volta. Para o resto, "Desfazer".
- **Erro**: o que houve + o que fazer; detalhe técnico recolhido.

## Acessibilidade

Tudo por teclado, foco sempre visível (anel laranja de 2 px), nomes acessíveis em botões de ícone, regiões anunciadas (`aria-live`) para progresso e resultado, alvos de no mínimo 24 px, zoom até 200% sem perda, tema de alto contraste do Windows respeitado (`forced-colors`).

## Voz

Português do Brasil e inglês escritos, não traduzidos. Direto, sem exclamação, sem culpa ("Este arquivo pede uma senha", e não "Senha inválida!"). "Fluxo", não "workflow", na interface em português.
