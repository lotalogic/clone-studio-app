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
 * Arabic (ar) strings for the stage page, Modern Standard Arabic.
 *
 * Machine-produced translation: needs review by a native speaker.
 *
 * Glossary (kept consistent with src/i18n/ar.ts):
 *   voice صوت · clone استنساخ · recording تسجيل · transcribe تفريغ نصي ·
 *   assistant المساعد · stage المنصة · install تثبيت · download تنزيل ·
 *   listening استماع · request طلب · selection التحديد · file ملف · folder مجلد ·
 *   access token رمز الوصول.
 * Digits stay Western (0-9).
 */
import type {Strings} from '../i18n';
import {plural} from '../plural';

export const AR: Strings = {
  install: {preparing: 'جارٍ التحضير', downloading: 'جارٍ التنزيل', installing: 'جارٍ التثبيت',
    finishing: 'جارٍ الإنهاء', installed: 'مثبّت', cancelled: 'أُلغي التثبيت', failed: 'فشل التثبيت'},
  ignored: {
    'not-recognised': "لم يتم التعرف على الصوت: قصير جدًا للتأكد من أنه أنت",
    'other-voice': "لم يكن ذلك صوتك",
    'own-voice': "كان ذلك صوتي",
    'clip-echo': "كان ذلك صوت المقطع",
    'no-words': "لم أفهم أي كلمة",
    asleep: (n: string) => `في وضع السكون: قل «${n}» لإيقاظي`,
    // Without a name (the user has not given one yet).
    hintUnnamed: 'قل جملة أطول',
    asleepUnnamed: 'في وضع السكون: اضغط «إيقاظ» لإيقاظي',
    blocked: "أنا محظور: انظر الشرح",
    busy: "كنت مشغولًا: اطلب مجددًا",
    'not-handled': "سمعتك لكنني لم أفعل شيئًا: أعد ما قلته",
    filterOff: "إيقاف مرشّح الصوت",
  },
  reconnecting: 'جارٍ إعادة الاتصال…',
  connecting: 'جارٍ الاتصال…',
  disconnected: 'غير متصل',
  noToken: 'افتح المنصة من Clone Studio: لا يتضمن هذا الرابط رمز وصول.',
  refused: 'رفضت المنصة هذه الصفحة. افتحها مجددًا من Clone Studio.',
  listening: 'يستمع',
  consentHelper: 'حدّد المربع للمتابعة.',
  volume: 'مستوى صوت الإخراج في النظام',
  usingVoice: (name: string) => `استخدام صوت ${name}`,
  clearActiveVoice: 'إيقاف استخدام هذا الصوت',
  close: 'إغلاق',
  cancel: 'إلغاء',
  record: 'تسجيل',
  stop: 'إيقاف',
  recordAgain: 'إعادة التسجيل',
  play: 'تشغيل',
  stopPlaying: 'إيقاف',
  pausePlaying: 'إيقاف مؤقت',
  resumePlaying: 'استئناف',
  playerPosition: 'موضع التشغيل',
  navBack: 'رجوع',
  navForward: 'تقدم',
  rangeStart: 'البداية',
  rangeEnd: 'النهاية',
  rangeLength: 'المدة',
  listenSelection: 'الاستماع إلى التحديد',
  selected: 'محدّد',
  verified: 'Clone Studio',
  verifiedHint: 'يعرضه Clone Studio نفسه، لا المساعد.',
  requestOf: (i, n) => `الطلب ${i} من ${n}`,
  secretSet: 'معيّن',
  secretUnset: 'غير معيّن',
  run: 'تشغيل',
  searchingWeb: 'جارٍ البحث في الويب',
  openPage: 'فتح',
  openPageLabel: (site) => `فتح ${site} في المتصفح`,
  you: 'أنت',
  assistant: 'المساعد',
  showMore: 'عرض الكل',
  showLess: 'عرض أقل',
  copy: 'نسخ',
  copied: 'تم النسخ',
  current: {inUse: 'قيد الاستخدام', assistant: 'صوت المساعد', default: 'افتراضي'},
  zoomImage: 'تكبير الصورة',
  pasteRefused: (why) => `لم يُلصق: ${why}`,
  pasteFailed: 'تعذّر إرسال المحتوى الملصق إلى التطبيق.',
  dropHere: 'أفلته لإعطائه للمساعد',
  files: {
    places: 'الأماكن',
    up: 'لأعلى',
    upHint: 'المجلد الأصل',
    name: 'الاسم',
    date: 'التاريخ',
    size: 'الحجم',
    length: 'المدة',
    sortBy: 'الفرز حسب',
    showAll: 'عرض كل الملفات',
    hidden: (n) =>
      plural('ar', n, {
        zero: 'لا توجد ملفات أخرى مخفية',
        one: 'ملف آخر مخفي',
        two: 'ملفان آخران مخفيان',
        few: `${n} ملفات أخرى مخفية`,
        many: `${n} ملفًا آخر مخفيًا`,
        other: `${n} ملف آخر مخفي`,
      }),
    empty: 'لا يوجد هنا ما يمكن استخدامه.',
    page: (i, n) => `الصفحة ${i} من ${n}`,
    prev: 'السابقة',
    next: 'التالية',
    folder: 'مجلد',
    cannotRead: 'تتعذّر قراءته',
    link: 'رابط',
    list: 'الملفات',
    back: 'رجوع',
    forward: 'تقدم',
    backHint: (apple: boolean) => `المجلد السابق (${apple ? '⌘' : 'Alt'}+←)`,
    forwardHint: (apple: boolean) => `المجلد التالي (${apple ? '⌘' : 'Alt'}+→)`,
    navigation: 'التنقل',
    selection: 'التحديد',
    remove: (name: string) => `إزالة ${name}`,
    clear: 'إلغاء تحديد الكل',
    open: 'فتح',
    openCount: (n: number) => `فتح (${n})`,
    selected: (n: number) => plural('ar', n, {zero: 'لا شيء محدد', one: 'عنصر واحد محدد', two: 'عنصران محددان', few: `${n} عناصر محددة`, many: `${n} عنصرًا محددًا`, other: `${n} عنصر محدد`}),
    noneSelected: 'لا شيء محدد',
    selectRow: (name: string) => `تحديد ${name}`,
  },
  press: {
    stop: 'إيقاف الإجابة',
    retry: 'إعادة المحاولة',
    wake: 'إيقاظ',
    finish: 'الإرسال الآن',
    pause: 'إيقاف الاستماع مؤقتًا',
    resume: 'استئناف الاستماع',
  },
  state: {
    idle: 'خامل',
    waiting: 'في انتظار صوتك',
    hearing: 'يستمع',
    transcribing: 'جارٍ التفريغ النصي',
    thinking: 'يفكّر',
    tool: 'يعمل',
    speaking: 'يتحدث',
    sleeping: 'نائم',
    paused: 'متوقف مؤقتًا',
    blocked: 'محظور',
    loading: 'جارٍ التحميل',
    ignored: 'تم تجاهل صوت آخر',
  },
  models: {
    group: 'النماذج النشطة',
    stt: 'التعرّف على الكلام',
    brain: 'الذكاء',
    tts: 'تركيب الكلام',
    notInstalled: 'غير مثبّت',
    notConfigured: 'غير مُعدّ',
  },
  actions: {
    sub: 'اختصارات',
    title: 'الإجراءات',
    heading: 'ماذا تريد أن تفعل؟',
    voices: 'إنشاء / استنساخ صوت',
    voicesHint: 'إدارة أصواتك أو استنساخ صوت جديد',
    generate: 'إنشاء رسالة صوتية',
    generateHint: 'اكتب أو أملِ نصًا يُقرأ بصوت مستنسخ',
    whatsapp: 'WhatsApp',
    whatsappHint: 'فتح WhatsApp داخل المساعد',
    projects: 'المشاريع',
    projectsHint: 'العمل على مشاريعك ومهام البرمجة',
  },
};
