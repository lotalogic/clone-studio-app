# Credits for the ZONOS3-Mini default voices

Each default voice is a ZONOS3-Mini speaker embedding (192 floats) computed
from one short recording; no audio is shipped. CC BY 4.0 requires the
credit, a link to the licence and an indication of changes (the change:
a speaker embedding was computed for ZONOS3-Mini). CC0 requires nothing;
the credit is given as courtesy. The app shows these lines in Voices
("Credits of the default voices") and on the install page.

Made by the speaker trial of 2026-11-24 (`~/Dev/zonos-default-voices/`,
cs-engine at commit 632999423186ffe08ed01258e676a562c62b82b9): the reference resampled to 44.1 kHz
(`zonos::audio::reference_npy`), `spk-encoder-cli` of the ZONOS3-Mini
runtime, the speaking rate measured as the app does (Qwen3-ASR transcript).
French: the user's choices (2026-11-25), not the trial's picks.

Added by the trial of 2026-11-25 (same method, same folder, `RESULTS.md`
section 2026-11-25): Mandarin, Japanese, Korean and a Dutch woman, and the
Dutch man replaced (the CML-TTS reader 11290 shipped the day before cut the
greeting). All from FLEURS, CC BY 4.0. Dutch is usable with limits (some
words misread). Arabic and Hebrew were measured but are not shipped (not
ready).

## Voix féminine (français) (`fr_f`)

- Voice derived from a recording in the CML-TTS dataset (Oliveira, Casanova, Candido Junior, Soares, Galvão Filho, "CML-TTS: A Multilingual Dataset for Speech Synthesis in Low-Resource Languages", TSD 2023), CC BY 4.0, itself from a public-domain LibriVox recording; reader id 12080. Changes: speaker embedding computed for ZONOS3-Mini. Clip selected by Kyutai (kyutai/tts-voices).
- Licence: CC BY 4.0 — https://creativecommons.org/licenses/by/4.0/
- Source: https://huggingface.co/kyutai/tts-voices/resolve/323332d33f997de8394f24a193e1a76df720e01a/cml-tts/fr/12080_11650_000047-0001.wav
- Reference SHA-256: `367011e670894516bf169cbd464546bf007f761b3d23a8b4be9c6c6e858aab69`
- Embedding SHA-256: `2d920c07755f4dfe4d433d241d34af24ef25fc997ada022504432280aec23a3e`

## Voix masculine (français) (`fr_m`)

- Voice from the Unmute Voice Donation Project by Kyutai (CC0; attribution not required, given as courtesy).
- Licence: CC0 1.0 — https://creativecommons.org/publicdomain/zero/1.0/
- Source: https://huggingface.co/kyutai/tts-voices/resolve/323332d33f997de8394f24a193e1a76df720e01a/voice-donations/2181.wav
- Reference SHA-256: `fc76ba5e8d2bfd8f265a17d46fcb7b6f66a2c8593f3c554bbaf200b48134e71a`
- Embedding SHA-256: `2fdd07e46486b805fc35fe884444ea25c22d4aca8a83313119feabd460ffae65`

## Female voice (English) (`en_f`)

- Voice from the Unmute Voice Donation Project by Kyutai (CC0; attribution not required, given as courtesy).
- Licence: CC0 1.0 — https://creativecommons.org/publicdomain/zero/1.0/
- Source: https://huggingface.co/kyutai/tts-voices/resolve/323332d33f997de8394f24a193e1a76df720e01a/voice-donations/Blake.wav
- Reference SHA-256: `e36629db536078cd75cfd619d095515de6659961738b2e34e8b70234b13a2dfb`
- Embedding SHA-256: `df0bbf51573179166d062e05f3756df5b5138daf9ed2dc72c6db4b22c7800b42`

## Male voice (English) (`en_m`)

- Voice from a public-domain LibriVox recording by reader Stuart Bell, selected in Voice-Zero (github.com/OwenTyme/voice-zero) and kyutai/tts-voices (CC0).
- Licence: CC0 1.0 (public-domain LibriVox recording) — https://creativecommons.org/publicdomain/zero/1.0/
- Source: https://huggingface.co/kyutai/tts-voices/resolve/323332d33f997de8394f24a193e1a76df720e01a/voice-zero/stuart_bell.wav
- Reference SHA-256: `00c7baeb2fb7a8c1c6198e045b5e853a7ccc04002a51a09b4be3dd7c96994f73`
- Embedding SHA-256: `857d7086ff4f3dbb2e3d7d061724ceb7330d0d57d7c8157a9d6df2884e114b0b`

## Weibliche Stimme (Deutsch) (`de_f`)

- Voice derived from a recording in the CML-TTS dataset (Oliveira, Casanova, Candido Junior, Soares, Galvão Filho, "CML-TTS: A Multilingual Dataset for Speech Synthesis in Low-Resource Languages", TSD 2023), CC BY 4.0, itself from a public-domain LibriVox recording; reader id 8223. Changes: speaker embedding computed for ZONOS3-Mini.
- Licence: CC BY 4.0 — https://creativecommons.org/licenses/by/4.0/
- Source: https://huggingface.co/datasets/ylacombe/cml-tts (revision 48aedd7a8ea08efc75cae3e81fbefa9720df0812, config german, split test, row 33; fetched through datasets-server.huggingface.co rows API)
- Reference SHA-256: `084872e4fce4c0bcfafcc9eb4241235bc07438b2eb2022add538edab7ff886dc`
- Embedding SHA-256: `eb4559ece33f010d0ed9622dd5774d7fe8b4a0a5e32ac973644332c9cda86a2b`

## Männliche Stimme (Deutsch) (`de_m`)

- Voice derived from a recording in the CML-TTS dataset (Oliveira, Casanova, Candido Junior, Soares, Galvão Filho, "CML-TTS: A Multilingual Dataset for Speech Synthesis in Low-Resource Languages", TSD 2023), CC BY 4.0, itself from a public-domain LibriVox recording; reader id 1054. Changes: speaker embedding computed for ZONOS3-Mini.
- Licence: CC BY 4.0 — https://creativecommons.org/licenses/by/4.0/
- Source: https://huggingface.co/datasets/ylacombe/cml-tts (revision 48aedd7a8ea08efc75cae3e81fbefa9720df0812, config german, split test, row 398; fetched through datasets-server.huggingface.co rows API)
- Reference SHA-256: `5dede29740871bbc82c010cdb552664ce86d310d9f1d54f7173dd1f02844153b`
- Embedding SHA-256: `0704ccb82293be3a850738e64cafb658b3ef0956249e07148c1e29b45ff7e854`

## Voz femenina (español) (`es_f`)

- Voice derived from a recording in the CML-TTS dataset (Oliveira, Casanova, Candido Junior, Soares, Galvão Filho, "CML-TTS: A Multilingual Dataset for Speech Synthesis in Low-Resource Languages", TSD 2023), CC BY 4.0, itself from a public-domain LibriVox recording; reader id 4747. Changes: speaker embedding computed for ZONOS3-Mini.
- Licence: CC BY 4.0 — https://creativecommons.org/licenses/by/4.0/
- Source: https://huggingface.co/datasets/ylacombe/cml-tts (revision 48aedd7a8ea08efc75cae3e81fbefa9720df0812, config spanish, split test, row 13; fetched through datasets-server.huggingface.co rows API)
- Reference SHA-256: `6a4ad1663350d36e0d657dba0711849fc77efc994a9ebe92661d4802386fe245`
- Embedding SHA-256: `5ed97b5461ae65f871e84e25bc6d6dc610bdd3b397c3153bc73752c5c4dd708f`

## Voz masculina (español) (`es_m`)

- Voice derived from a recording in the CML-TTS dataset (Oliveira, Casanova, Candido Junior, Soares, Galvão Filho, "CML-TTS: A Multilingual Dataset for Speech Synthesis in Low-Resource Languages", TSD 2023), CC BY 4.0, itself from a public-domain LibriVox recording; reader id 3468. Changes: speaker embedding computed for ZONOS3-Mini.
- Licence: CC BY 4.0 — https://creativecommons.org/licenses/by/4.0/
- Source: https://huggingface.co/datasets/ylacombe/cml-tts (revision 48aedd7a8ea08efc75cae3e81fbefa9720df0812, config spanish, split test, row 151; fetched through datasets-server.huggingface.co rows API)
- Reference SHA-256: `35ce02205c6f23aed8b0b59e8e3253351a05ac0514a192ca311a34e370c74a56`
- Embedding SHA-256: `d098e2347fd7842a9d59f27626f82337c7bfaa90fce3f57fc4baaac57eb00990`

## Voce femminile (italiano) (`it_f`)

- Voice derived from a recording in the CML-TTS dataset (Oliveira, Casanova, Candido Junior, Soares, Galvão Filho, "CML-TTS: A Multilingual Dataset for Speech Synthesis in Low-Resource Languages", TSD 2023), CC BY 4.0, itself from a public-domain LibriVox recording; reader id 7458. Changes: speaker embedding computed for ZONOS3-Mini.
- Licence: CC BY 4.0 — https://creativecommons.org/licenses/by/4.0/
- Source: https://huggingface.co/datasets/ylacombe/cml-tts (revision 48aedd7a8ea08efc75cae3e81fbefa9720df0812, config italian, split test, row 181; fetched through datasets-server.huggingface.co rows API)
- Reference SHA-256: `7baa5c6ee8198d6b20545c26cb90b65973814d9212a2bc43411b6c842f0e7eae`
- Embedding SHA-256: `35d21a1f6a667a084a744d7fdf93cbedaef99a670a559bed12f8307d9a5cc56c`

## Voce maschile (italiano) (`it_m`)

- Voice derived from a recording in the CML-TTS dataset (Oliveira, Casanova, Candido Junior, Soares, Galvão Filho, "CML-TTS: A Multilingual Dataset for Speech Synthesis in Low-Resource Languages", TSD 2023), CC BY 4.0, itself from a public-domain LibriVox recording; reader id 8582. Changes: speaker embedding computed for ZONOS3-Mini.
- Licence: CC BY 4.0 — https://creativecommons.org/licenses/by/4.0/
- Source: https://huggingface.co/datasets/ylacombe/cml-tts (revision 48aedd7a8ea08efc75cae3e81fbefa9720df0812, config italian, split test, row 62; fetched through datasets-server.huggingface.co rows API)
- Reference SHA-256: `68b2cef32562cc89394ab2fa60955e5c0e98135cc93315f0f41bf861c5fbced4`
- Embedding SHA-256: `78b4e183cb64d0267e519490bc5dc1b957129b0b589742d9222bd3535682ec3b`

## Voz feminina (português) (`pt_f`)

- Voice derived from a recording in the CML-TTS dataset (Oliveira, Casanova, Candido Junior, Soares, Galvão Filho, "CML-TTS: A Multilingual Dataset for Speech Synthesis in Low-Resource Languages", TSD 2023), CC BY 4.0, itself from a public-domain LibriVox recording; reader id 11247. Changes: speaker embedding computed for ZONOS3-Mini.
- Licence: CC BY 4.0 — https://creativecommons.org/licenses/by/4.0/
- Source: https://huggingface.co/datasets/ylacombe/cml-tts (revision 48aedd7a8ea08efc75cae3e81fbefa9720df0812, config portuguese, split test, row 384; fetched through datasets-server.huggingface.co rows API)
- Reference SHA-256: `b5a86ec5b503daa70426b30d83faf7e08aeb7f3dfe43a56d3d322540d2aa9b0a`
- Embedding SHA-256: `93785c7e31bc3d6f86e4e578a413408d77b605655240a843631bf917f33b0277`

## Voz masculina (português) (`pt_m`)

- Voice derived from a recording in the CML-TTS dataset (Oliveira, Casanova, Candido Junior, Soares, Galvão Filho, "CML-TTS: A Multilingual Dataset for Speech Synthesis in Low-Resource Languages", TSD 2023), CC BY 4.0, itself from a public-domain LibriVox recording; reader id 12670. Changes: speaker embedding computed for ZONOS3-Mini.
- Licence: CC BY 4.0 — https://creativecommons.org/licenses/by/4.0/
- Source: https://huggingface.co/datasets/ylacombe/cml-tts (revision 48aedd7a8ea08efc75cae3e81fbefa9720df0812, config portuguese, split test, row 301; fetched through datasets-server.huggingface.co rows API)
- Reference SHA-256: `77a7fdebb42c5b5c942bac3a0a42a50d5f3f285073a0aaa558858dd2be1e5398`
- Embedding SHA-256: `3e8344dfe2b440ed9c7c61ba0d94852e940c36caf3c457bbb465e2a8cd5fbc77`

## Vrouwelijke stem (Nederlands) (`nl_f`)

- Voice derived from a Dutch recording in the FLEURS dataset (Conneau, Ma, Khanuja, Zhang, Axelrod, Dalmia, Riesa, Rivera, Bapna, "FLEURS: Few-shot Learning Evaluation of Universal Representations of Speech", arXiv:2205.12446, 2022), Google, CC BY 4.0; clip nl_nl/train/10001762917384736681.wav. Changes: speaker embedding computed for ZONOS3-Mini.
- Licence: CC BY 4.0 — https://creativecommons.org/licenses/by/4.0/
- Source: https://huggingface.co/datasets/google/fleurs/resolve/70bb2e84b976b7e960aa89f1c648e09c59f894dd/data/nl_nl/audio/train.tar.gz (member 10001762917384736681.wav; metadata in data/nl_nl/train.tsv)
- Reference SHA-256: `40ac85da04ec49417e54396e081b8ebed007e35b7674ca38c9e3d13a12cf93ff`
- Embedding SHA-256: `feb4d62f11a6e80f76ff1b96bed2f276bdfff79399db970231b794571c434f23`

## Mannelijke stem (Nederlands) (`nl_m`)

- Voice derived from a Dutch recording in the FLEURS dataset (Conneau, Ma, Khanuja, Zhang, Axelrod, Dalmia, Riesa, Rivera, Bapna, "FLEURS: Few-shot Learning Evaluation of Universal Representations of Speech", arXiv:2205.12446, 2022), Google, CC BY 4.0; clip nl_nl/train/10035466137726558965.wav. Changes: speaker embedding computed for ZONOS3-Mini.
- Licence: CC BY 4.0 — https://creativecommons.org/licenses/by/4.0/
- Source: https://huggingface.co/datasets/google/fleurs/resolve/70bb2e84b976b7e960aa89f1c648e09c59f894dd/data/nl_nl/audio/train.tar.gz (member 10035466137726558965.wav; metadata in data/nl_nl/train.tsv)
- Reference SHA-256: `0048f63b2e7591df5aff47097b5741d96ef6333fe89f6637c41a66211a2345c6`
- Embedding SHA-256: `3de26cc4999a2d5e5e5217809d5ee4c003c849de75280ae923c51d9cae31c33e`

## 女声（中文） (`zh_f`)

- Voice derived from a Mandarin Chinese recording in the FLEURS dataset (Conneau, Ma, Khanuja, Zhang, Axelrod, Dalmia, Riesa, Rivera, Bapna, "FLEURS: Few-shot Learning Evaluation of Universal Representations of Speech", arXiv:2205.12446, 2022), Google, CC BY 4.0; clip cmn_hans_cn/train/10118314636464153280.wav. Changes: speaker embedding computed for ZONOS3-Mini.
- Licence: CC BY 4.0 — https://creativecommons.org/licenses/by/4.0/
- Source: https://huggingface.co/datasets/google/fleurs/resolve/70bb2e84b976b7e960aa89f1c648e09c59f894dd/data/cmn_hans_cn/audio/train.tar.gz (member 10118314636464153280.wav; metadata in data/cmn_hans_cn/train.tsv)
- Reference SHA-256: `0257c970eb43b790c8bfab5817bcf9781b7cf7814466d694f01490afc8b66ded`
- Embedding SHA-256: `c98da966893cf5defb8e9259fc1ba31a8a5ebe96f921ff8e164b20e871da46a7`

## 男声（中文） (`zh_m`)

- Voice derived from a Mandarin Chinese recording in the FLEURS dataset (Conneau, Ma, Khanuja, Zhang, Axelrod, Dalmia, Riesa, Rivera, Bapna, "FLEURS: Few-shot Learning Evaluation of Universal Representations of Speech", arXiv:2205.12446, 2022), Google, CC BY 4.0; clip cmn_hans_cn/train/10009480476880474721.wav. Changes: speaker embedding computed for ZONOS3-Mini.
- Licence: CC BY 4.0 — https://creativecommons.org/licenses/by/4.0/
- Source: https://huggingface.co/datasets/google/fleurs/resolve/70bb2e84b976b7e960aa89f1c648e09c59f894dd/data/cmn_hans_cn/audio/train.tar.gz (member 10009480476880474721.wav; metadata in data/cmn_hans_cn/train.tsv)
- Reference SHA-256: `445c1afef03f26dd4076cdb5ceaeb39aa1831c3a4afc64c882ab7cced56ea200`
- Embedding SHA-256: `d597f159e7b34ceaab7e601aa3eab9cad6bbf944f10301df0df5fd9d0d0db1c8`

## 女性の声（日本語） (`ja_f`)

- Voice derived from a Japanese recording in the FLEURS dataset (Conneau, Ma, Khanuja, Zhang, Axelrod, Dalmia, Riesa, Rivera, Bapna, "FLEURS: Few-shot Learning Evaluation of Universal Representations of Speech", arXiv:2205.12446, 2022), Google, CC BY 4.0; clip ja_jp/train/10137455817059523569.wav. Changes: speaker embedding computed for ZONOS3-Mini.
- Licence: CC BY 4.0 — https://creativecommons.org/licenses/by/4.0/
- Source: https://huggingface.co/datasets/google/fleurs/resolve/70bb2e84b976b7e960aa89f1c648e09c59f894dd/data/ja_jp/audio/train.tar.gz (member 10137455817059523569.wav; metadata in data/ja_jp/train.tsv)
- Reference SHA-256: `d924626a9eb8fe484e6ab3c397b4c0c561366beda4ba22aa20f29ef92f97bfd1`
- Embedding SHA-256: `074455ef31426f90935f60cfa83630f68cc516bd8a565dadd7f84b2ba1b4da9b`

## 男性の声（日本語） (`ja_m`)

- Voice derived from a Japanese recording in the FLEURS dataset (Conneau, Ma, Khanuja, Zhang, Axelrod, Dalmia, Riesa, Rivera, Bapna, "FLEURS: Few-shot Learning Evaluation of Universal Representations of Speech", arXiv:2205.12446, 2022), Google, CC BY 4.0; clip ja_jp/train/10061082085012994791.wav. Changes: speaker embedding computed for ZONOS3-Mini.
- Licence: CC BY 4.0 — https://creativecommons.org/licenses/by/4.0/
- Source: https://huggingface.co/datasets/google/fleurs/resolve/70bb2e84b976b7e960aa89f1c648e09c59f894dd/data/ja_jp/audio/train.tar.gz (member 10061082085012994791.wav; metadata in data/ja_jp/train.tsv)
- Reference SHA-256: `83350eb675a057c08d0e0fa894532c77bb12278cb9caf1bf009eac3b533a4b27`
- Embedding SHA-256: `77a73247d43348b9e88e0aa9be704172fbc839c1e563cfb08cb5b13235666bc1`

## 여성 음성 (한국어) (`ko_f`)

- Voice derived from a Korean recording in the FLEURS dataset (Conneau, Ma, Khanuja, Zhang, Axelrod, Dalmia, Riesa, Rivera, Bapna, "FLEURS: Few-shot Learning Evaluation of Universal Representations of Speech", arXiv:2205.12446, 2022), Google, CC BY 4.0; clip ko_kr/train/10030969438461356594.wav. Changes: speaker embedding computed for ZONOS3-Mini.
- Licence: CC BY 4.0 — https://creativecommons.org/licenses/by/4.0/
- Source: https://huggingface.co/datasets/google/fleurs/resolve/70bb2e84b976b7e960aa89f1c648e09c59f894dd/data/ko_kr/audio/train.tar.gz (member 10030969438461356594.wav; metadata in data/ko_kr/train.tsv)
- Reference SHA-256: `8b4fd3b5f1b8d1e32bafda7fccc27f08a7245ade2bbbb2af783323914c20c211`
- Embedding SHA-256: `aa26288fddf4db70589cd67609ea69cf877592615e57cebaf73eef62c16ddab9`

## 남성 음성 (한국어) (`ko_m`)

- Voice derived from a Korean recording in the FLEURS dataset (Conneau, Ma, Khanuja, Zhang, Axelrod, Dalmia, Riesa, Rivera, Bapna, "FLEURS: Few-shot Learning Evaluation of Universal Representations of Speech", arXiv:2205.12446, 2022), Google, CC BY 4.0; clip ko_kr/train/10169671885861298393.wav. Changes: speaker embedding computed for ZONOS3-Mini.
- Licence: CC BY 4.0 — https://creativecommons.org/licenses/by/4.0/
- Source: https://huggingface.co/datasets/google/fleurs/resolve/70bb2e84b976b7e960aa89f1c648e09c59f894dd/data/ko_kr/audio/train.tar.gz (member 10169671885861298393.wav; metadata in data/ko_kr/train.tsv)
- Reference SHA-256: `d4fce3f1b5c7927d40ce120cb97cdcd37dcd63e51a5326481af7b9654d7660d5`
- Embedding SHA-256: `1a2e71398e454c3e1cb95807e38eafde604916be710a487d1ea0db1cc8543bba`

## Dataset: FLEURS

- A. Conneau, M. Ma, S. Khanuja, Y. Zhang, V. Axelrod, S. Dalmia, J. Riesa, C. Rivera, A. Bapna, "FLEURS: Few-shot Learning Evaluation of Universal Representations of Speech", arXiv:2205.12446, 2022. Google. https://huggingface.co/datasets/google/fleurs (revision 70bb2e84b976b7e960aa89f1c648e09c59f894dd) — CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/). Read speech by native speakers; the dataset gives no speaker names or ids, so the credit names the clip.
- The change notice above (a 192-value speaker embedding was computed for ZONOS3-Mini; the recording itself is not distributed) applies to the FLEURS voices too.
