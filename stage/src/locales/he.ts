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

/**
 * Hebrew (he) strings for the stage page.
 *
 * MACHINE TRANSLATION: produced by a machine translation and needs review by
 * a native Hebrew speaker before release.
 *
 * Conventions (as in src/i18n/he.ts): buttons use the infinitive, statuses
 * use nouns or present participles, gender-neutral phrasing where possible,
 * no niqqud.
 *
 * Glossary (kept consistent with src/i18n/he.ts):
 *   voice קול · clone שיבוט / לשבט · recording / take הקלטה ·
 *   transcribe לתמלל · assistant העוזר · stage הבמה · install להתקין /
 *   התקנה · download להוריד / הורדה · listening הקשבה · request בקשה ·
 *   selection בחירה · file קובץ · folder תיקייה · access token אסימון גישה
 */
import type {Strings} from '../i18n';
import {plural} from '../plural';

export const HE: Strings = {
  install: {preparing: 'מכינים', downloading: 'מורידים', installing: 'מתקינים',
    finishing: 'מסיימים', installed: 'מותקן', cancelled: 'ההתקנה בוטלה', failed: 'ההתקנה נכשלה'},
  ignored: {
    'not-recognised': "הקול לא זוהה: קצר מדי כדי להיות בטוח שזה אתה",
    'other-voice': "זה לא היה הקול שלך",
    'own-voice': "זה היה הקול שלי",
    'clip-echo': "זה היה הצליל של הקטע",
    'no-words': "לא הבנתי מילים",
    asleep: (n: string) => `במצב שינה: אמור „${n}” כדי להעיר אותי`,
    // Without a name (the user has not given one yet).
    hintUnnamed: 'אמור משפט ארוך יותר',
    asleepUnnamed: 'במצב שינה: לחץ על „להעיר” כדי להעיר אותי',
    blocked: "אני חסום: ראה את ההסבר",
    busy: "הייתי עסוק: בקש שוב",
    'not-handled': "שמעתי אבל לא עשיתי עם זה דבר: אמור זאת שוב",
    filterOff: "כיבוי מסנן הקול",
  },
  reconnecting: 'מתחברים מחדש…',
  connecting: 'מתחברים…',
  disconnected: 'מנותק',
  noToken: 'יש לפתוח את הבמה מתוך Clone Studio: לקישור הזה אין אסימון גישה.',
  refused: 'הבמה דחתה את הדף הזה. יש לפתוח אותו שוב מתוך Clone Studio.',
  listening: 'מקשיב',
  consentHelper: 'יש לסמן את התיבה כדי להמשיך.',
  volume: 'עוצמת הפלט של המערכת',
  usingVoice: (name: string) => `שימוש בקול ${name}`,
  clearActiveVoice: 'הפסק להשתמש בקול זה',
  close: 'לסגור',
  cancel: 'ביטול',
  record: 'להקליט',
  stop: 'לעצור',
  recordAgain: 'להקליט שוב',
  play: 'לנגן',
  stopPlaying: 'לעצור',
  pausePlaying: 'השהיה',
  resumePlaying: 'המשך',
  playerPosition: 'מיקום ההשמעה',
  navBack: 'חזרה',
  navForward: 'קדימה',
  rangeStart: 'התחלה',
  rangeEnd: 'סוף',
  rangeLength: 'אורך',
  listenSelection: 'להאזין לבחירה',
  selected: 'נבחר',
  verified: 'Clone Studio',
  verifiedHint: 'מוצג על ידי Clone Studio עצמו, לא על ידי העוזר.',
  requestOf: (i, n) => `בקשה ${i} מתוך ${n}`,
  secretSet: 'מוגדר',
  secretUnset: 'לא מוגדר',
  run: 'להריץ',
  searchingWeb: 'מחפש באינטרנט',
  openPage: 'לפתוח',
  openPageLabel: (site) => `לפתוח את ${site} בדפדפן`,
  you: 'את/ה',
  assistant: 'העוזר',
  showMore: 'להציג הכול',
  showLess: 'להציג פחות',
  copy: 'העתקה',
  copied: 'הועתק',
  current: {inUse: 'בשימוש', assistant: 'הקול של העוזר', default: 'ברירת מחדל'},
  zoomImage: 'להגדיל את התמונה',
  pasteRefused: (why) => `לא הודבק: ${why}`,
  pasteFailed: 'לא ניתן היה לשלוח את התוכן המודבק לאפליקציה.',
  dropHere: 'לשחרר כדי למסור לעוזר',
  files: {
    places: 'מיקומים',
    up: 'למעלה',
    upHint: 'תיקיית האב',
    name: 'שם',
    date: 'תאריך',
    size: 'גודל',
    length: 'אורך',
    sortBy: 'מיון לפי',
    showAll: 'להציג את כל הקבצים',
    hidden: (n) =>
      plural('he', n, {
        one: 'קובץ אחד נוסף מוסתר',
        two: 'שני קבצים נוספים מוסתרים',
        other: `${n} קבצים נוספים מוסתרים`,
      }),
    empty: 'אין כאן שום דבר שאפשר להשתמש בו.',
    page: (i, n) => `עמוד ${i} מתוך ${n}`,
    prev: 'הקודם',
    next: 'הבא',
    folder: 'תיקייה',
    cannotRead: 'לא ניתן לקריאה',
    link: 'קישור',
    list: 'קבצים',
    back: 'אחורה',
    forward: 'קדימה',
    backHint: (apple: boolean) => `התיקייה הקודמת (${apple ? '⌘' : 'Alt'}+←)`,
    forwardHint: (apple: boolean) => `התיקייה הבאה (${apple ? '⌘' : 'Alt'}+→)`,
    navigation: 'ניווט',
    selection: 'בחירה',
    remove: (name: string) => `הסרת ${name}`,
    clear: 'ביטול כל הבחירה',
    open: 'פתיחה',
    openCount: (n: number) => `פתיחה (${n})`,
    selected: (n: number) => plural('he', n, {one: 'פריט אחד נבחר', two: 'שני פריטים נבחרו', other: `${n} פריטים נבחרו`}),
    noneSelected: 'לא נבחר דבר',
    selectRow: (name: string) => `בחירת ${name}`,
  },
  press: {
    stop: 'לעצור את התשובה',
    retry: 'לנסות שוב',
    wake: 'להעיר',
    finish: 'לשלוח עכשיו',
    pause: 'להשהות את ההקשבה',
    resume: 'לחדש את ההקשבה',
  },
  state: {
    idle: 'במנוחה',
    waiting: 'ממתין לקול שלך',
    hearing: 'מקשיב',
    transcribing: 'מתמלל',
    thinking: 'חושב',
    tool: 'עובד',
    speaking: 'מדבר',
    sleeping: 'ישן',
    paused: 'מושהה',
    blocked: 'חסום',
    loading: 'בטעינה',
    ignored: 'קול אחר נדחה',
  },
  models: {
    group: 'מודלים פעילים',
    stt: 'זיהוי דיבור',
    brain: 'בינה',
    tts: 'סינתזת דיבור',
    notInstalled: 'לא מותקן',
    notConfigured: 'לא מוגדר',
  },
  actions: {
    sub: 'קיצורי דרך',
    title: 'פעולות',
    heading: 'מה תרצה לעשות?',
    voices: 'יצירה / שכפול קול',
    voicesHint: 'ניהול הקולות שלך או שכפול קול חדש',
    generate: 'יצירת הודעה קולית',
    generateHint: 'הקלד או הכתב טקסט שיוקרא בקול משוכפל',
    whatsapp: 'WhatsApp',
    whatsappHint: 'פתח את WhatsApp בתוך העוזר',
    projects: 'פרויקטים',
    projectsHint: 'עבודה על הפרויקטים ומשימות הקוד שלך',
  },
};
