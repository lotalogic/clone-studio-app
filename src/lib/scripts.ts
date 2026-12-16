/****************************************************************************
**
** Copyright (C) 2026 Vince Ricosti
** Contact: https://https://lotalogic.com/#contact
**
** This file is part of Clone Studio.
**
** $CS_BEGIN_LICENSE:AGPL$
** Commercial License Usage
** Licensees holding a valid commercial Clone Studio license may use this
** file in accordance with the commercial license agreement provided with
** the Software or, alternatively, in accordance with the terms contained
** in a written agreement between you and the copyright holder. For
** licensing terms and conditions see the file COMMERCIAL.md.
**
** GNU Affero General Public License Usage
** Alternatively, this file may be used under the terms of the GNU Affero
** General Public License version 3 as published by the Free Software
** Foundation and appearing in the file LICENSE included in the packaging
** of this file. Please review the following information to ensure the
** GNU Affero General Public License version 3 requirements will be met:
** https://www.gnu.org/licenses/agpl-3.0.html.
**
** SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-CloneStudio-Commercial
** $CS_END_LICENSE$
**
****************************************************************************/

import type {LanguageId} from './api';

/** A voice language: what the cloned voice speaks, not the UI language. */
export interface Language {
  id: LanguageId;
  /** Name in the language itself; the UI-language name is in `i18n`. */
  nativeName: string;
  /**
   * The text the user reads for the reference recording. About 25 words, so
   * 8 to 10 s at a relaxed pace: the backend keeps at most 10 s of speech,
   * and a longer text would lose its end. Each one is phonetically varied
   * and leaves room for the reader's regional accent.
   */
  /** Short test sentence spoken automatically right after cloning. */
  firstWords: string;
  script: string;
}

export const LANGUAGES: Language[] = [
  {
    id: 'fr',
    nativeName: 'Français',
    firstWords: 'Bonjour, voici ma nouvelle voix.',
    // Numbers are digits on purpose: 97, 71 and 80 come out as
    // quatre-vingt-dix-sept / soixante et onze / quatre-vingts in France,
    // nonante-sept / septante et un in Belgium, and huitante in parts of
    // Switzerland. Kept short and plain: one sentence, the three numbers.
    script:
      'Samedi, nous serons 71 à table pour fêter les 97 ans de mon voisin, ' +
      'au 80 de la rue des Lilas.',
  },
  {
    id: 'en',
    nativeName: 'English',
    firstWords: 'Hello, this is my new voice.',
    // Rhotic r (car, four, water), the trap-bath split (half, can't,
    // after), t-flapping (water, bottle) and the two "scone"s all differ
    // between British, American, Irish, Australian and other speakers.
    script:
      'On Saturday we drove to the harbour. Laura bought a hot water bottle ' +
      'and half a dozen scones, then laughed: “We can’t park the car here ' +
      'after four.”',
  },
  {
    id: 'de',
    nativeName: 'Deutsch',
    firstWords: 'Hallo, das ist meine neue Stimme.',
    // Final -ig (zwanzig, Bahnsteig: -ich in the north, -ik in the south),
    // "st" and "sp" (Bahnsteig, spät), "ch" and the r all vary between
    // Germany, Austria and Switzerland.
    script:
      'Am Samstag fuhr mein Onkel mit dem Zug nach Hamburg. Zwanzig Kinder ' +
      'warteten am Bahnsteig, und es gab Kirschkuchen bis spät in die Nacht.',
  },
  {
    id: 'es',
    nativeName: 'Español',
    firstWords: 'Hola, esta es mi nueva voz.',
    // c and z against s (Lucía, cerezas, zapatos, plaza: distinción or
    // seseo), ll (calle, llovía: yeísmo, rehilamiento), and final s that
    // some speakers aspirate.
    script:
      'El sábado, mi abuela Lucía salió a la calle con sus zapatos nuevos. ' +
      'Llovía, pero compramos cerezas en la plaza.',
  },
  {
    id: 'it',
    nativeName: 'Italiano',
    firstWords: 'Ciao, questa è la mia nuova voce.',
    // Open and closed e and o, voiced or voiceless s (casa, cosa, chiesa),
    // doubling across words (a casa, di più), and Tuscan aspiration of c.
    script:
      'Domenica siamo andati a casa della nonna, vicino alla chiesa. Lei ' +
      'preparava una torta di pesche. Che cosa vuoi di più?',
  },
  {
    id: 'pt',
    nativeName: 'Português',
    firstWords: 'Olá, esta é a minha nova voz.',
    // Worded to read naturally in both Portugal and Brazil. "t" and "d"
    // before i (tia, Diana, tarde), final s, unstressed vowels and the r
    // (rua, correram, chuva) carry most of the difference.
    script:
      'Ontem à tarde, a tia Diana fez um bolo de laranja. As crianças ' +
      'correram pela rua, e depois ouvimos a chuva cair devagar.',
  },
  {
    id: 'nl',
    nativeName: 'Nederlands',
    firstWords: 'Hallo, dit is mijn nieuwe stem.',
    // The g (hard in the north, soft in the south and Flanders), w, ui and
    // the r all vary; Scheveningen is the classic test word.
    script:
      'Gisteren fietsten we met z’n vieren naar Scheveningen. Het waaide ' +
      'hard, maar in een huisje aan de duinen dronken we warme chocolademelk.',
  },
];

export const findLanguage = (id: LanguageId | null) =>
  LANGUAGES.find((l) => l.id === id) ?? null;
