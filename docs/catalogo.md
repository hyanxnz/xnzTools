# Catálogo

Gerado por `cargo run -p xnz-cli -- --lang pt catalog --markdown > docs/catalogo.md`; não edite à mão.

153 ferramentas. A coluna CLI diz como chamar cada uma no terminal; as opções aparecem com `xnz info <id>`.

## Imagens

| Ferramenta | O que faz | Id | CLI | Precisa de |
|---|---|---|---|---|
| Converter imagens | Muda imagens para outro formato, inclusive fotos de celular e de câmera. | `image.convert` | `xnz run` |  |
| Comprimir imagens | Diminui o tamanho dos arquivos de imagem, por qualidade ou até um limite. | `image.compress` | `xnz run` |  |
| Redimensionar imagens | Altera as dimensões de imagens e GIFs. | `image.resize` | `xnz run` |  |
| Cortar imagens | Corta imagens em uma proporção ou na área escolhida. | `image.crop` | `xnz run` |  |
| Girar imagens | Gira, espelha ou endireita imagens. | `image.rotate` | `xnz run` |  |
| Adicionar bordas | Estende imagens até uma proporção ou com margens, sem cortar. | `image.canvas` | `xnz run` |  |
| Dividir imagem em partes | Corta uma imagem em uma grade de partes iguais, para carrosséis ou sprites. | `image.slices` | `xnz run` |  |
| Ajustar imagens | Altera luz, cor, nitidez e desfoque, ou aplica um efeito. | `image.adjust` | `xnz run` |  |
| Adicionar marca d'água | Coloca um texto ou logotipo sobre as imagens. | `image.watermark` | `xnz run` |  |
| Remover metadados | Apaga localização, câmera e outros dados ocultos das imagens. | `image.strip` | `xnz run` |  |
| Ver metadados da imagem | Mostra câmera, localização e outros dados guardados em uma imagem. | `image.metadata` | `xnz run` |  |
| Criar ícones | Transforma uma imagem ou SVG em ícone do Windows ou em um conjunto completo para sites. | `image.icon` | `xnz run` |  |
| Ajustar para redes sociais | Adapta imagens ao tamanho, formato e limites exigidos por cada serviço. | `image.platform` | `xnz run` |  |
| Criar folha de imagens | Organiza várias imagens em uma grade, como folha de contato ou de sprites. | `image.sheet` | `xnz run` |  |
| Criar GIF com imagens | Junta imagens em um GIF, WebP ou PNG animado. | `image.animate` | `xnz run` |  |
| Comparar imagens | Mostra o que mudou entre duas imagens e quanto. | `image.compare` |  |  |
| Extrair texto de imagem | Reconhece o texto de fotos e capturas de tela, sem sair do computador. | `image.ocr` | `xnz run` |  |

## Vídeo

| Ferramenta | O que faz | Id | CLI | Precisa de |
|---|---|---|---|---|
| Converter vídeos | Muda o vídeo para MP4, MKV, WebM, MOV ou AVI, sem perder qualidade quando o conteúdo já serve no novo formato. | `video.convert` | `xnz run` | FFmpeg |
| Comprimir vídeos | Deixa os vídeos menores, por qualidade ou para caber em um tamanho máximo. | `video.compress` | `xnz run` | FFmpeg |
| Cortar vídeos | Mantém só o trecho do vídeo entre dois momentos. | `video.trim` | `xnz run` | FFmpeg |
| Juntar vídeos | Une vários vídeos em um só, na ordem, adaptando todos ao tamanho do primeiro. | `video.join` | `xnz run` | FFmpeg |
| Extrair áudio do vídeo | Salva o som do vídeo como arquivo de áudio. | `video.audio` | `xnz run` | FFmpeg |
| Remover áudio do vídeo | Tira o som e mantém a imagem intacta. | `video.mute` | `xnz run` | FFmpeg |
| Vídeo para GIF | Transforma um trecho do vídeo em GIF ou WebP animado. | `video.gif` | `xnz run` | FFmpeg |
| Mudar velocidade do vídeo | Acelera ou desacelera o vídeo, com o som acompanhando. | `video.speed` | `xnz run` | FFmpeg |
| Redimensionar vídeos | Reduz a resolução ou a taxa de quadros dos vídeos. | `video.resize` | `xnz run` | FFmpeg |
| Recortar vídeos | Recorta a imagem em um formato como vertical ou quadrado, ou em uma área exata. | `video.crop` | `xnz run` | FFmpeg |
| Girar vídeos | Gira ou espelha a imagem de forma definitiva, em qualquer player. | `video.rotate` | `xnz run` | FFmpeg |
| Extrair quadros | Salva quadros do vídeo como imagens. | `video.frames` | `xnz run` | FFmpeg |
| Folha de miniaturas | Cria uma única imagem com miniaturas do vídeo inteiro. | `video.sheet` | `xnz run` | FFmpeg |
| Legendas em vídeo | Grava a legenda na imagem, adiciona como faixa ou salva a que está dentro do vídeo. | `video.subtitles` | `xnz run` | FFmpeg |
| Preparar vídeo para enviar | Ajusta o vídeo aos limites do Discord, do WhatsApp, do GitHub ou de figurinha do Telegram. | `video.platform` | `xnz run` | FFmpeg |
| Detalhes de mídia | Mostra codecs, resolução, taxa de bits e tags de um vídeo ou áudio. | `media.info` | `xnz run` | FFmpeg |

## Áudio

| Ferramenta | O que faz | Id | CLI | Precisa de |
|---|---|---|---|---|
| Converter áudio | Muda o áudio para MP3, M4A, Opus, OGG, FLAC ou WAV, mantendo tags e capa quando possível. | `audio.convert` | `xnz run` | FFmpeg |
| Cortar áudio | Mantém só um trecho do áudio, com fade opcional. | `audio.trim` | `xnz run` | FFmpeg |
| Juntar áudios | Une vários áudios em um só, na ordem, com transição suave opcional. | `audio.join` | `xnz run` | FFmpeg |
| Nivelar volume | Leva o som de áudios ou vídeos a um volume padrão, sem distorção. | `audio.normalize` | `xnz run` | FFmpeg |
| Mudar volume | Aumenta ou diminui o volume de áudios ou vídeos. | `audio.volume` | `xnz run` | FFmpeg |
| Reduzir ruído | Diminui ruídos de fundo constantes, como chiado, ventilador e zumbido. | `audio.denoise` | `xnz run` | FFmpeg |
| Mudar velocidade e tom | Muda a velocidade e o tom do áudio, um sem afetar o outro. | `audio.speed` | `xnz run` | FFmpeg |
| Inverter áudio | Faz o áudio tocar de trás para frente. | `audio.reverse` | `xnz run` | FFmpeg |
| Remover silêncio | Encurta as pausas de uma gravação, ou corta só o silêncio das pontas. | `audio.silence` | `xnz run` | FFmpeg |
| Editar tags de música | Muda título, artista, álbum, capa e outras tags sem mexer no som. | `audio.tags` | `xnz run` | FFmpeg |
| Gravar áudio | Grava o microfone, ou o que está tocando no computador, em um arquivo WAV. | `audio.record` |  |  |

## PDF

| Ferramenta | O que faz | Id | CLI | Precisa de |
|---|---|---|---|---|
| Juntar PDFs | Junta vários PDFs em um só arquivo, na ordem que você escolher. | `pdf.merge` | `xnz run` |  |
| Dividir PDF | Separa um PDF em vários arquivos menores. | `pdf.split` | `xnz run` |  |
| Extrair ou remover páginas | Cria um PDF só com as páginas que você quer. | `pdf.extract` | `xnz run` |  |
| Organizar páginas | Reordena, gira, remove e repete as páginas de um PDF. | `pdf.organize` | `xnz run` |  |
| Girar páginas do PDF | Gira todas ou algumas páginas de um PDF. | `pdf.rotate` | `xnz run` |  |
| Comprimir PDF | Deixa um PDF menor, principalmente reduzindo as imagens. | `pdf.compress` | `xnz run` |  |
| Imagens para PDF | Coloca uma ou mais imagens em um PDF, uma por página. | `pdf.from_images` | `xnz run` |  |
| PDF para imagens | Salva cada página de um PDF como imagem. | `pdf.to_images` | `xnz run` |  |
| Extrair imagens do PDF | Salva as imagens que estão dentro de um PDF na qualidade original. | `pdf.extract_images` | `xnz run` |  |
| PDF para texto | Extrai o texto de um PDF para um arquivo .txt. | `pdf.text` | `xnz run` |  |
| Marca d'água em PDF | Escreve um texto sobre as páginas de um PDF. | `pdf.watermark` | `xnz run` |  |
| Numerar páginas do PDF | Coloca números nas páginas de um PDF. | `pdf.page_numbers` | `xnz run` |  |
| Várias páginas por folha | Coloca 2 ou 4 páginas em cada folha ou prepara um livreto para imprimir e dobrar. | `pdf.nup` | `xnz run` |  |
| Proteger PDF | Criptografa um PDF para que só abra com senha. | `pdf.protect` | `xnz run` |  |
| Remover senha do PDF | Salva uma cópia que abre sem senha. É preciso saber a senha atual. | `pdf.unlock` | `xnz run` |  |
| Editar propriedades do PDF | Altera ou remove título, autor e outras propriedades de um PDF. | `pdf.metadata` | `xnz run` |  |
| Detalhes do PDF | Mostra páginas, tamanhos, fontes, propriedades e proteção de um PDF. | `pdf.info` | `xnz run` |  |
| Tornar PDF pesquisável | Reconhece páginas digitalizadas e permite buscar e copiar o texto. | `pdf.ocr` | `xnz run` |  |

## Arquivos e pastas

| Ferramenta | O que faz | Id | CLI | Precisa de |
|---|---|---|---|---|
| Renomear arquivos em massa | Mostra todos os nomes novos antes de mudar qualquer coisa, e dá para desfazer. | `files.rename` |  |  |
| Encontrar arquivos duplicados | Encontra arquivos com conteúdo idêntico e manda as cópias extras para a lixeira. | `files.duplicates` |  |  |
| Organizar uma pasta | Separa arquivos soltos em subpastas por tipo, data, extensão ou regras suas, e dá para desfazer. | `files.organize` |  |  |
| Compactar arquivos | Junta arquivos e pastas em um único zip, 7z ou tar, com senha opcional. | `files.archive` | `xnz run` |  |
| Extrair arquivo compactado | Abre arquivos zip, 7z, tar, gz, xz, zst e bz2 em uma pasta. | `files.extract` | `xnz run` |  |
| Ver o que ocupa espaço | Mostra quais pastas e arquivos são os maiores em um disco ou em uma pasta. | `files.disk_usage` |  |  |
| Comparar duas pastas | Lista o que existe só em um dos lados e o que é diferente entre duas pastas. | `files.compare_folders` |  |  |
| Comparar dois arquivos | Diz se dois arquivos são idênticos e mostra onde está a primeira diferença. | `files.compare` |  |  |
| Calcular e conferir hashes | Calcula os códigos MD5, SHA e BLAKE3 dos seus arquivos ou confere com uma lista. | `files.checksum` |  |  |
| Criar arquivo de checksums | Salva uma lista de hashes que permite conferir os arquivos depois. | `files.checksum_file` | `xnz run` |  |
| Criptografar um arquivo | Protege com senha uma cópia de qualquer arquivo, no formato aberto age. | `files.encrypt` | `xnz run` |  |
| Descriptografar um arquivo | Abre um arquivo age que foi protegido com senha. | `files.decrypt` | `xnz run` |  |
| Dividir arquivo em partes | Corta um arquivo grande em partes numeradas, com um hash para conferir depois. | `files.split` | `xnz run` |  |
| Juntar partes de arquivo | Reúne partes numeradas como .001 e .002 e confere o resultado. | `files.join` | `xnz run` |  |
| Converter codificação de texto | Corrige acentos quebrados convertendo arquivos de texto para UTF-8 ou outra codificação. | `files.encoding` | `xnz run` |  |
| Ver detalhes do arquivo | Mostra tamanho, datas, tipo real e hash de um arquivo, ou os totais de uma pasta. | `files.info` | `xnz run` |  |
| Encontrar pastas e arquivos vazios | Lista pastas sem nada dentro e arquivos sem conteúdo, prontos para ir para a lixeira. | `files.empty` |  |  |
| Alterar datas do arquivo | Faz uma cópia do arquivo com outras datas de modificação e criação. | `files.timestamps` | `xnz run` |  |
| Listar conteúdo da pasta | Salva os nomes de tudo o que há em uma pasta como árvore de texto, planilha ou Markdown. | `files.listing` | `xnz run` |  |

## Código e dados

| Ferramenta | O que faz | Id | CLI | Precisa de |
|---|---|---|---|---|
| Converter arquivos em Base64 | Transforma um arquivo em texto Base64 ou data URI, e o texto de volta em arquivo. | `dev.base64_file` |  |  |
| Formatar JSON | Indenta, compacta ou valida JSON e mostra o lugar exato de cada erro. | `dev.json` | `xnz text` |  |
| Consultar JSON | Seleciona e transforma partes de um JSON com filtros jq. | `dev.json_query` | `xnz text` |  |
| Gerar tipos a partir de JSON | Escreve definições de tipos que combinam com um exemplo de JSON. | `dev.json_types` | `xnz text` |  |
| Converter formatos de dados | Converte entre JSON, YAML, TOML, CSV e XML e avisa quando algo se perde. | `dev.data` | `xnz text` |  |
| Formatar XML | Indenta ou compacta XML e mostra onde ele está malformado. | `dev.xml` | `xnz text` |  |
| Ver CSV | Mostra um arquivo CSV como tabela, detectando o separador e o tipo de cada coluna. | `dev.csv` |  |  |
| Codificar ou decodificar Base64 | Transforma texto em Base64 e de volta, com prévia quando o conteúdo não é texto. | `dev.base64` | `xnz text` |  |
| Entidades HTML | Transforma &amp; em & e caracteres especiais em entidades. | `dev.entities` | `xnz text` |  |
| Codificar ou decodificar URLs | Transforma espaços e caracteres especiais em %20 e semelhantes, e de volta. | `dev.url` | `xnz text` |  |
| Inspecionar uma URL | Separa um endereço em partes e lista os parâmetros decodificados. | `dev.url_parts` | `xnz text` |  |
| Escapar texto para código | Prepara um texto para entrar em JSON, JavaScript, regex, terminal, SQL ou CSV, e desfaz. | `dev.escape` | `xnz text` |  |
| Calcular hash de texto | Calcula MD5, SHA-1, SHA-256, SHA-512, BLAKE3 e CRC32 de um texto de uma vez. | `dev.hash` | `xnz text` |  |
| Gerar UUIDs | Cria identificadores únicos: UUID v4 e v7, ULID e Nano ID. | `dev.uuid` | `xnz text` |  |
| Inspecionar um JWT | Mostra o que há dentro de um token, se ele venceu e se a assinatura confere. | `dev.jwt` |  |  |
| Testar expressões regulares | Destaca as correspondências e os grupos enquanto você digita e mostra a substituição. | `dev.regex` |  |  |
| Formatar SQL | Organiza uma consulta para ficar fácil de ler ou a reduz a uma linha. | `dev.sql` | `xnz text` |  |
| Converter bases numéricas | Mostra um número em decimal, hexadecimal, binário, octal e qualquer outra base. | `dev.number_base` | `xnz text` |  |
| Converter timestamps | Transforma timestamps Unix em datas e datas em timestamps, em qualquer fuso horário. | `dev.timestamp` | `xnz text` |  |
| Explicar um agendamento cron | Diz em palavras quando uma expressão cron roda e lista as próximas vezes. | `dev.cron` | `xnz text` |  |
| Visualizar Markdown | Mostra como o Markdown vai ficar e exporta como página da web. | `dev.markdown` |  |  |
| Inspecionar caracteres | Diz o nome de cada caractere de um texto e aponta os invisíveis e os parecidos com outros. | `dev.unicode` |  |  |
| Gerar dados fictícios | Inventa pessoas para testes, em JSON, CSV ou SQL. | `dev.fake` | `xnz text` |  |
| Formatar código | Organiza JavaScript, TypeScript, CSS, HTML, Markdown, YAML e GraphQL. | `dev.format` |  |  |

## Texto

| Ferramenta | O que faz | Id | CLI | Precisa de |
|---|---|---|---|---|
| Contar palavras e caracteres | Conta caracteres, palavras, frases e parágrafos e lista as palavras mais usadas. | `text.stats` | `xnz text` |  |
| Trocar maiúsculas e minúsculas | Passa o texto para maiúsculas, minúsculas, título ou estilos de programação. | `text.case` | `xnz text` |  |
| Ordenar e arrumar linhas | Ordena, numera, embaralha ou apara linhas e remove as repetidas. | `text.lines` | `xnz text` |  |
| Filtrar linhas | Mantém ou remove as linhas que contêm um texto. | `text.filter` | `xnz text` |  |
| Localizar e substituir | Troca todas as ocorrências de um texto, com expressões regulares se quiser. | `text.replace` | `xnz text` |  |
| Limpar texto | Remove espaços sobrando, caracteres invisíveis e outros restos de textos copiados. | `text.clean` | `xnz text` |  |
| Criar slug | Transforma títulos em nomes para links e arquivos, sem acentos nem espaços. | `text.slug` | `xnz text` |  |
| Extrair dados de um texto | Tira de um texto todos os e-mails, links, telefones, datas e outros padrões. | `text.extract` | `xnz text` |  |
| Converter listas | Transforma linhas em lista separada por vírgulas e vice-versa, com aspas ou o que quiser em volta. | `text.list` | `xnz text` |  |
| Quebrar linhas | Quebra linhas longas em uma largura definida ou as junta de volta em parágrafos. | `text.wrap` | `xnz text` |  |
| Traduzir códigos | Transforma texto em binário, hexadecimal, código Morse, ROT13 ou alfabeto fonético, e de volta. | `text.codes` | `xnz text` |  |
| Gerar texto de exemplo | Escreve um texto de preenchimento para testar um layout antes do texto real. | `text.lorem` | `xnz text` |  |
| Preencher modelo com tabela | Repete um texto para cada linha de uma tabela, trocando {{coluna}} pelos valores. | `text.merge` | `xnz text` |  |
| Comparar textos | Mostra duas versões lado a lado com cada diferença marcada. | `text.diff` |  |  |

## Cores e design

| Ferramenta | O que faz | Id | CLI | Precisa de |
|---|---|---|---|---|
| Simular daltonismo | Mostra como pessoas com daltonismo veem uma imagem. | `image.colorblind` | `xnz run` |  |
| Extrair paleta de cores | Encontra as cores principais de uma imagem. | `image.palette` |  |  |
| Converter SVG em imagem | Transforma desenhos SVG em PNG, JPG ou WebP em qualquer tamanho. | `svg.render` | `xnz run` |  |
| Otimizar SVG | Diminui arquivos SVG e confere se o desenho continua igual. | `svg.optimize` | `xnz run` |  |
| Fontes instaladas | Lista as fontes deste computador com o seu texto de exemplo, os estilos e o local do arquivo. | `design.fonts` |  |  |
| Capturar cor da tela | Pega a cor exata de qualquer ponto da tela, pronta para copiar. | `design.color_picker` |  |  |
| Converter cor | Mostra uma cor em HEX, RGB, HSL, OKLCH, CMYK e outros formatos. | `design.color` |  |  |
| Criar paleta | Gera tons e combinações a partir de uma cor. | `design.palette` |  |  |
| Criar gradiente | Monta um gradiente e entrega o CSS pronto. | `design.gradient` |  |  |
| Verificar contraste | Diz se um texto é legível sobre um fundo, pelas regras WCAG. | `design.contrast` |  |  |
| Calcular proporção | Acha a medida que falta para manter a proporção. | `design.ratio` |  |  |
| Criar sombra | Ajusta uma sombra na tela e entrega o CSS pronto. | `design.shadow` |  |  |

## Rede e sistema

| Ferramenta | O que faz | Id | CLI | Precisa de |
|---|---|---|---|---|
| Status da rede | Mostra adaptadores de rede, endereços IP, roteador e servidores DNS, sem enviar nada. | `net.status` |  |  |
| IP público | Pergunta a um serviço à sua escolha qual endereço a sua conexão mostra na internet. | `net.public_ip` |  | internet |
| Ping | Mede quanto tempo um computador ou site leva para responder e quantas respostas se perdem. | `net.ping` |  | internet |
| Consulta DNS | Mostra os registros DNS de um domínio, como respondidos pelo servidor que você escolher. | `net.dns` |  | internet |
| Diagnosticar conexão | Verifica cada etapa, do adaptador até um site, e diz onde está a falha. | `net.diagnose` |  | internet |
| Verificar portas | Diz se as portas TCP de um computador ou servidor estão abertas, fechadas ou filtradas. | `net.port` |  | internet |
| Inspecionar endereço web | Mostra status, redirecionamentos, cabeçalhos, tempos e certificado de um endereço web. | `net.http` |  | internet |
| Calculadora de sub-redes | Calcula faixa, máscara, broadcast e quantidade de hosts a partir de um endereço IP com máscara. | `net.cidr` | `xnz text` |  |

## Dia a dia

| Ferramenta | O que faz | Id | CLI | Precisa de |
|---|---|---|---|---|
| Gerar senhas | Cria senhas fortes, frases-senha fáceis de digitar e PINs neste computador. | `general.password` | `xnz text` |  |
| Escrever números por extenso | Escreve números e valores em dinheiro por extenso, além de ordinais e algarismos romanos. | `general.spell_number` | `xnz text` |  |
| Criar QR codes | Gera QR codes de links, textos, Wi-Fi e contatos, em SVG ou PNG. | `general.qr` |  |  |
| Criar códigos de barras | Gera códigos de barras de produtos, envios e 2D, calculando o dígito verificador. | `general.barcode` |  |  |
| Ler QR codes e códigos de barras | Encontra os códigos em uma imagem ou captura de tela e mostra o que dizem. | `general.scan` |  |  |
| Gerar e validar documentos | Gera CPF, CNPJ e outros números para testar software, ou valida os que você já tem. | `br.documents` | `xnz text` |  |
| Criar Pix copia e cola | Monta o código copia e cola de uma cobrança Pix com a sua chave, sem usar a internet. | `br.pix` | `xnz text` |  |
| Informações do sistema | Lista a versão do Windows, processador, memória, vídeo, discos e telas deste computador. | `system.info` |  |  |
| Converter unidades | Comprimento, massa, temperatura, área, volume, velocidade, dados e mais. | `general.units` |  |  |
| Calculadora | Calcula expressões inteiras e guarda as contas da sessão. | `general.calculator` |  |  |
| Calcular porcentagem | Descontos, aumentos, variação e quanto um número é de outro. | `general.percent` |  |  |
| Calcular datas | Dias entre datas, idade, dias úteis e somas de prazo. | `general.dates` |  |  |
| Comparar fusos horários | Mostra a mesma hora em várias cidades. | `general.timezones` |  |  |
| Cronômetro e timer | Conta o tempo com voltas ou avisa quando ele acaba. | `general.timer` |  |  |
