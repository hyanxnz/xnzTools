# Segurança e privacidade

## Política de rede

O aplicativo não faz nenhuma conexão por conta própria: sem telemetria, sem verificação de atualização, sem fontes ou scripts remotos. O WebView2, componente do Windows que desenha a interface, busca configurações da Microsoft ao abrir; por isso a janela roda com a rede cortada (`OFFLINE` em `src-tauri/src/shell.rs`) e as ferramentas de rede usam só o núcleo em Rust. `scripts/offline.ps1` comprova: abre o aplicativo e lista qualquer conexão externa dele e dos processos do navegador. Conexões só ocorrem em:

| Ação do usuário | Destino |
|---|---|
| Consultar IP público | serviço mostrado na tela antes do clique |
| Ping, DNS, porta, cabeçalhos HTTP, diagnóstico | host informado pelo usuário |
| Instalar componente opcional | URL fixa no código, com SHA-256 conferido antes de extrair |

Ferramentas de rede têm `network: true` no registro; a interface sinaliza todas.

## Dados guardados

Em `%APPDATA%\xnzTools` (ou `data\` ao lado do executável na versão portátil): preferências, favoritos, presets, workflows e histórico. O histórico guarda ferramenta, data e nomes de arquivo, **nunca conteúdo**; pode ser desligado, limitado ou apagado. Texto colado e senhas geradas nunca são gravados.

## Modelo de ameaças

| Ameaça | Defesa |
|---|---|
| Imagem/PDF malicioso que esgota memória | Limites de dimensão e alocação nos decodificadores; orçamento global de memória no motor |
| Pânico em decodificador de terceiros | `catch_unwind` por item; vira erro daquele arquivo |
| Zip slip (`..\..\x`) e bomba de compactação | Caminhos normalizados e confinados ao destino; limites de tamanho total, razão e quantidade |
| Playlist/legenda que faz o FFmpeg abrir URL | `-protocol_whitelist file,pipe`; argumentos passados como vetor, nunca por shell |
| SVG com referência externa | Resolução de `href` externo desativada |
| HTML malicioso na pré-visualização de Markdown | HTML bruto escapado, `iframe` com sandbox e sem scripts |
| Conteúdo injetado na interface | CSP sem origem remota nem script inline; permissões do Tauri mínimas; a interface não tem acesso direto a disco |
| Arquivo parcial após falha | Resultado montado em área temporária no destino e movido só ao concluir |
| Componente adulterado | SHA-256 fixo no código-fonte |

Como relatar uma falha: [SECURITY.md](../SECURITY.md).
