# Prosa

**Comunicação descentralizada**: chat, voz, vídeo e tela em redes criadas pelas próprias pessoas, sem uma empresa no meio. Cada rede vive no computador de quem a criou, os amigos entram por um link, e uma rede não depende da outra. Mensagens, voz, câmera e tela são cifradas de ponta a ponta. Para Windows, feito em Rust, com um app Android para entrar nas mesmas redes. Não há senha: quem tem o link entra só com um nome.

**[Site](https://joenesbotelho-pixel.github.io/prosa/)** · **[Baixar para Windows](https://github.com/joenesbotelho-pixel/prosa/releases/latest/download/Prosa-Windows.exe)** · **[Baixar para Android](https://github.com/joenesbotelho-pixel/prosa/releases/latest/download/Prosa-Android.apk)**

![Uma sala de voz no Prosa, no PC e no celular](docs/img/capa.jpg)

## Usar

1. Baixe e abra o instalador do Windows. Não pede administrador. Para gerar o instalador a partir do código, rode `montar.ps1` (botão direito, "Executar com o PowerShell"); ele sai na pasta `dist`.
2. Abra o **Prosa** pelo menu Iniciar. Para um amigo, basta mandar o link do site.
3. Escolha **Minha rede**, escreva seu nome e entre. Em **Pessoas**, copie seu link e mande a um amigo.
4. O amigo escolhe **Tenho um link**, cola, escreve o nome dele e entra. O pedido de amizade chega sozinho.

O link tem esta forma: `prosa:?rede=<chave>&amigo=<nome>&chave=<marca>`. A chave identifica a rede, que é achada pela mesma tabela distribuída que os torrents usam.

Durante um vídeo, passe o mouse por cima para ver os controles. Dois cliques abrem a tela cheia; um clique alterna entre destaque e grade; o botão direito tem o volume de cada pessoa.

Para excluir uma conversa, clique nela com o botão direito e escolha **Excluir conversa**. Ela some só para você; se a outra pessoa também a excluir, as mensagens são apagadas do PC da rede. Uma mensagem nova traz a conversa de volta, sem as antigas.

## No Android

1. Baixe o APK no celular (Android 9 ou mais novo), abra o arquivo e permita a instalação. Para gerá-lo a partir do código, rode `montar-android.ps1`; ele sai na pasta `dist`.
2. Toque em um link `prosa:` ou cole-o na entrada, escreva seu nome e entre. Não há senha: cada nome pertence ao aparelho que entrou com ele, então use no celular um nome diferente do que usa no PC.

Dá para conversar por escrito e por voz e assistir à câmera e à tela dos outros. O celular não transmite câmera nem tela, e não cria uma rede: isso é com o PC. As ligações só tocam com o app aberto; durante uma chamada, a voz continua com a tela apagada, e o vídeo para enquanto o app não está à vista.

O Android só atualiza um app assinado com a mesma chave. Guarde uma cópia de `android/prosa.jks` e `android/chave.properties`, e não as publique.

## O que saber antes

- A rede só fica no ar enquanto o Prosa de quem a criou estiver aberto. As mensagens ficam no PC dessa pessoa.
- Vídeo e voz passam pelo PC de quem criou a rede. Com 8 Mbps e 4 pessoas assistindo, são cerca de 32 Mbps de envio.
- Quem tem o link entra na rede. Ao sair da conta, o nome fica livre para outra pessoa, que não consegue abrir as mensagens cifradas de antes.
- Use fone de ouvido: não há cancelamento de eco.
- O modo **Jogo** entra no processo do jogo, como no OBS. Em jogos com anti-cheat, use **Janela**.
- Quem está na sua rede, e os servidores de apoio que ajudam a conectar, podem ver seu IP.
- Para achar esses servidores, o Prosa consulta o DNS do seu sistema e também DNS públicos (Cloudflare, Google e Quad9), porque o do provedor pode falhar.

## Cifra de ponta a ponta

O PC de quem criou a rede guarda e repassa tudo, mas não abre o conteúdo. Cada aparelho cria uma chave secreta, que não sai dele. O código está em `link/src/safe.rs`.

- **Mensagens:** cada uma é cifrada com uma chave de uso único (ChaCha20-Poly1305), selada para cada pessoa do canal (X25519) e assinada por quem escreveu (Ed25519).
- **Voz, câmera e tela:** cada participante tem uma chave própria na chamada, trocada sempre que alguém entra ou sai.
- **Contra troca de chaves:** o Prosa guarda a chave de cada pessoa na primeira vez que a vê e avisa se ela mudar. O link de amigo leva uma marca da chave de quem o mandou, então quem hospeda não consegue se passar por essa pessoa. Para conferir as outras, compare o **Código de segurança**, nos três pontos da conversa.

O que ela não cobre:

- Quem hospeda vê nomes, amizades, servidores, canais, membros, horários e o tamanho do que passa. Também pode apagar, atrasar ou repetir mensagens guardadas.
- Nos servidores, a lista de membros vem de quem hospeda. Só quem aparece nela consegue ler, então repare em nomes que você não conhece.
- Quem entra em um servidor não lê o que foi escrito antes. Se você perder ou trocar o aparelho, as mensagens antigas não abrem mais.
- Quem conseguir a chave secreta guardada no seu aparelho pode abrir as mensagens antigas que também obtiver: não há sigilo futuro.
- Mensagens de versões anteriores continuam sem cifra e aparecem marcadas.
- O código não passou por auditoria independente.

## Isolamento

O vídeo e o som que chegam dos outros são decodificados em um processo separado, dentro de um AppContainer do Windows: sem acesso a arquivos, à rede ou à abertura de programas. O restante do aplicativo roda como um programa comum.

No Android, o vídeo é decodificado pelo sistema, fora do app. A voz é decodificada dentro dele, sob o isolamento normal de aplicativos.

## Partes

| Pasta | O que faz |
| --- | --- |
| `app` | Janela e aparelhos de áudio no Windows |
| `link` | O que PC e celular têm em comum: conexão entre os aparelhos, cifra de ponta a ponta e tratamento da voz |
| `android` | App Android em Kotlin; `android/native` é a ponte para o `link` |
| `server` | Contas, amigos, canais, mensagens e repasse de mídia; roda dentro do app |
| `capture` | Captura e codificação com a libobs, em processo próprio |
| `decoder` | Decodificação isolada |

Testes: `cargo test --workspace`. Os que usam a tela e a internet de verdade: `cargo test -p prosa --test pipeline -- --include-ignored`.

## Créditos

Ideia e desenvolvimento: [Joenes Botelho](https://github.com/joenesbotelho-pixel), com ajuda do Claude, IA da Anthropic, no código, nos testes e no site.

## Licença

GPL-3.0, porque usa a libobs. Se distribuir o programa, ofereça também o código-fonte. Fonte Figtree (OFL) e ícones Phosphor (MIT); os textos estão em `app/assets`.
