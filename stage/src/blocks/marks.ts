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
 * The marks of the assistant's providers, in their own colours: fixed data
 * compiled into the page and the window, never built from anything the
 * server or a model sends (a scene only names an icon of `scene::ICONS`).
 * Each mark is a small SVG fragment as nodes `[tag, attributes, children]`;
 * where each comes from, its licence and its colours: `ATTRIBUTION.md`
 * beside this file. The names and logos are trademarks of their owners,
 * used only to identify their products.
 *
 * Three values are resolved when a mark is drawn: `ink` (a fill: the text
 * colour, for the marks that are one colour by nature, so they read on both
 * themes), `soft` (an opacity: the lighter part of such a mark) and `@` in
 * an id or a reference (a prefix unique to the drawing, so two copies of
 * one mark on a page do not share a gradient or a filter).
 */
export type MarkNode = [tag: string, attrs: Record<string, string>, children?: MarkNode[]];

export interface Mark {
  viewBox: string;
  nodes: MarkNode[];
}

/** How `ink`, `soft` and `@` are resolved for one drawing. */
export interface MarkContext {
  ink: string;
  soft: string;
  uid: string;
}

export const resolveMarkValue = (name: string, value: string, c: MarkContext): string =>
  name === 'd' ? value : value === 'ink' ? c.ink : value === 'soft' ? c.soft : value.replace(/@/g, `${c.uid}-`);

const escapeXml = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/"/g, '&quot;');

const nodeXml = ([tag, attrs, children]: MarkNode, c: MarkContext): string =>
  `<${tag}${Object.entries(attrs)
    .map(([k, v]) => ` ${k}="${escapeXml(resolveMarkValue(k, v, c))}"`)
    .join('')}>${(children ?? []).map((n) => nodeXml(n, c)).join('')}</${tag}>`;

/** A mark as a standalone SVG document (an image source for a canvas). */
export const markDocument = (mark: Mark, c: MarkContext): string =>
  `<svg xmlns="http://www.w3.org/2000/svg" viewBox="${mark.viewBox}" width="96" height="96">${mark.nodes.map((n) => nodeXml(n, c)).join('')}</svg>`;

export const MARKS: Record<string, Mark> = {
  claude: {
    viewBox: '0 0 24 24',
    nodes: [
      ['path', {d: 'M4.709 15.955l4.72-2.647.08-.23-.08-.128H9.2l-.79-.048-2.698-.073-2.339-.097-2.266-.122-.571-.121L0 11.784l.055-.352.48-.321.686.06 1.52.103 2.278.158 1.652.097 2.449.255h.389l.055-.157-.134-.098-.103-.097-2.358-1.596-2.552-1.688-1.336-.972-.724-.491-.364-.462-.158-1.008.656-.722.881.06.225.061.893.686 1.908 1.476 2.491 1.833.365.304.145-.103.019-.073-.164-.274-1.355-2.446-1.446-2.49-.644-1.032-.17-.619a2.97 2.97 0 01-.104-.729L6.283.134 6.696 0l.996.134.42.364.62 1.414 1.002 2.229 1.555 3.03.456.898.243.832.091.255h.158V9.01l.128-1.706.237-2.095.23-2.695.08-.76.376-.91.747-.492.584.28.48.685-.067.444-.286 1.851-.559 2.903-.364 1.942h.212l.243-.242.985-1.306 1.652-2.064.73-.82.85-.904.547-.431h1.033l.76 1.129-.34 1.166-1.064 1.347-.881 1.142-1.264 1.7-.79 1.36.073.11.188-.02 2.856-.606 1.543-.28 1.841-.315.833.388.091.395-.328.807-1.969.486-2.309.462-3.439.813-.042.03.049.061 1.549.146.662.036h1.622l3.02.225.79.522.474.638-.079.485-1.215.62-1.64-.389-3.829-.91-1.312-.329h-.182v.11l1.093 1.068 2.006 1.81 2.509 2.33.127.578-.322.455-.34-.049-2.205-1.657-.851-.747-1.926-1.62h-.128v.17l.444.649 2.345 3.521.122 1.08-.17.353-.608.213-.668-.122-1.374-1.925-1.415-2.167-1.143-1.943-.14.08-.674 7.254-.316.37-.729.28-.607-.461-.322-.747.322-1.476.389-1.924.315-1.53.286-1.9.17-.632-.012-.042-.14.018-1.434 1.967-2.18 2.945-1.726 1.845-.414.164-.717-.37.067-.662.401-.589 2.388-3.036 1.44-1.882.93-1.086-.006-.158h-.055L4.132 18.56l-1.13.146-.487-.456.061-.746.231-.243 1.908-1.312-.006.006z', fill: '#D97757', 'fill-rule': 'evenodd'}],
    ],
  },
  chatgpt: {
    viewBox: '0 0 24 24',
    nodes: [
      ['path', {d: 'M9.205 8.658v-2.26c0-.19.072-.333.238-.428l4.543-2.616c.619-.357 1.356-.523 2.117-.523 2.854 0 4.662 2.212 4.662 4.566 0 .167 0 .357-.024.547l-4.71-2.759a.797.797 0 00-.856 0l-5.97 3.473zm10.609 8.8V12.06c0-.333-.143-.57-.429-.737l-5.97-3.473 1.95-1.118a.433.433 0 01.476 0l4.543 2.617c1.309.76 2.189 2.378 2.189 3.948 0 1.808-1.07 3.473-2.76 4.163zM7.802 12.703l-1.95-1.142c-.167-.095-.239-.238-.239-.428V5.899c0-2.545 1.95-4.472 4.591-4.472 1 0 1.927.333 2.712.928L8.23 5.067c-.285.166-.428.404-.428.737v6.898zM12 15.128l-2.795-1.57v-3.33L12 8.658l2.795 1.57v3.33L12 15.128zm1.796 7.23c-1 0-1.927-.332-2.712-.927l4.686-2.712c.285-.166.428-.404.428-.737v-6.898l1.974 1.142c.167.095.238.238.238.428v5.233c0 2.545-1.974 4.472-4.614 4.472zm-5.637-5.303l-4.544-2.617c-1.308-.761-2.188-2.378-2.188-3.948A4.482 4.482 0 014.21 6.327v5.423c0 .333.143.571.428.738l5.947 3.449-1.95 1.118a.432.432 0 01-.476 0zm-.262 3.9c-2.688 0-4.662-2.021-4.662-4.519 0-.19.024-.38.047-.57l4.686 2.71c.286.167.571.167.856 0l5.97-3.448v2.26c0 .19-.07.333-.237.428l-4.543 2.616c-.619.357-1.356.523-2.117.523zm5.899 2.83a5.947 5.947 0 005.827-4.756C22.287 18.339 24 15.84 24 13.296c0-1.665-.713-3.282-1.998-4.448.119-.5.19-.999.19-1.498 0-3.401-2.759-5.947-5.946-5.947-.642 0-1.26.095-1.88.31A5.962 5.962 0 0010.205 0a5.947 5.947 0 00-5.827 4.757C1.713 5.447 0 7.945 0 10.49c0 1.666.713 3.283 1.998 4.448-.119.5-.19 1-.19 1.499 0 3.401 2.759 5.946 5.946 5.946.642 0 1.26-.095 1.88-.309a5.96 5.96 0 004.162 1.713z', fill: 'ink', 'fill-rule': 'evenodd'}],
    ],
  },
  gemini: {
    viewBox: '0 0 24 24',
    nodes: [
      ['path', {d: 'M20.616 10.835a14.147 14.147 0 01-4.45-3.001 14.111 14.111 0 01-3.678-6.452.503.503 0 00-.975 0 14.134 14.134 0 01-3.679 6.452 14.155 14.155 0 01-4.45 3.001c-.65.28-1.318.505-2.002.678a.502.502 0 000 .975c.684.172 1.35.397 2.002.677a14.147 14.147 0 014.45 3.001 14.112 14.112 0 013.679 6.453.502.502 0 00.975 0c.172-.685.397-1.351.677-2.003a14.145 14.145 0 013.001-4.45 14.113 14.113 0 016.453-3.678.503.503 0 000-.975 13.245 13.245 0 01-2.003-.678z', fill: '#3186FF'}],
      ['path', {d: 'M20.616 10.835a14.147 14.147 0 01-4.45-3.001 14.111 14.111 0 01-3.678-6.452.503.503 0 00-.975 0 14.134 14.134 0 01-3.679 6.452 14.155 14.155 0 01-4.45 3.001c-.65.28-1.318.505-2.002.678a.502.502 0 000 .975c.684.172 1.35.397 2.002.677a14.147 14.147 0 014.45 3.001 14.112 14.112 0 013.679 6.453.502.502 0 00.975 0c.172-.685.397-1.351.677-2.003a14.145 14.145 0 013.001-4.45 14.113 14.113 0 016.453-3.678.503.503 0 000-.975 13.245 13.245 0 01-2.003-.678z', fill: 'url(#@g0)'}],
      ['path', {d: 'M20.616 10.835a14.147 14.147 0 01-4.45-3.001 14.111 14.111 0 01-3.678-6.452.503.503 0 00-.975 0 14.134 14.134 0 01-3.679 6.452 14.155 14.155 0 01-4.45 3.001c-.65.28-1.318.505-2.002.678a.502.502 0 000 .975c.684.172 1.35.397 2.002.677a14.147 14.147 0 014.45 3.001 14.112 14.112 0 013.679 6.453.502.502 0 00.975 0c.172-.685.397-1.351.677-2.003a14.145 14.145 0 013.001-4.45 14.113 14.113 0 016.453-3.678.503.503 0 000-.975 13.245 13.245 0 01-2.003-.678z', fill: 'url(#@g1)'}],
      ['path', {d: 'M20.616 10.835a14.147 14.147 0 01-4.45-3.001 14.111 14.111 0 01-3.678-6.452.503.503 0 00-.975 0 14.134 14.134 0 01-3.679 6.452 14.155 14.155 0 01-4.45 3.001c-.65.28-1.318.505-2.002.678a.502.502 0 000 .975c.684.172 1.35.397 2.002.677a14.147 14.147 0 014.45 3.001 14.112 14.112 0 013.679 6.453.502.502 0 00.975 0c.172-.685.397-1.351.677-2.003a14.145 14.145 0 013.001-4.45 14.113 14.113 0 016.453-3.678.503.503 0 000-.975 13.245 13.245 0 01-2.003-.678z', fill: 'url(#@g2)'}],
      ['defs', {}, [
        ['linearGradient', {gradientUnits: 'userSpaceOnUse', id: '@g0', x1: '7', x2: '11', y1: '15.5', y2: '12'}, [
          ['stop', {'stop-color': '#08B962'}],
          ['stop', {offset: '1', 'stop-color': '#08B962', 'stop-opacity': '0'}],
        ]],
        ['linearGradient', {gradientUnits: 'userSpaceOnUse', id: '@g1', x1: '8', x2: '11.5', y1: '5.5', y2: '11'}, [
          ['stop', {'stop-color': '#F94543'}],
          ['stop', {offset: '1', 'stop-color': '#F94543', 'stop-opacity': '0'}],
        ]],
        ['linearGradient', {gradientUnits: 'userSpaceOnUse', id: '@g2', x1: '3.5', x2: '17.5', y1: '13.5', y2: '12'}, [
          ['stop', {'stop-color': '#FABC12'}],
          ['stop', {offset: '.46', 'stop-color': '#FABC12', 'stop-opacity': '0'}],
        ]],
      ]],
    ],
  },
  antigravity: {
    viewBox: '22 21.5 91 91',
    nodes: [
      ['g', {transform: 'translate(12 10)'}, [
        ['path', {d: 'M89.6992 93.695C94.3659 97.195 101.366 94.8617 94.9492 88.445C75.6992 69.7783 79.7825 18.445 55.8659 18.445C31.9492 18.445 36.0325 69.7783 16.7825 88.445C9.78251 95.445 17.3658 97.195 22.0325 93.695C40.1159 81.445 38.9492 59.8617 55.8659 59.8617C72.7825 59.8617 71.6159 81.445 89.6992 93.695Z', fill: '#3186FF'}],
        ['mask', {id: '@m', maskUnits: 'userSpaceOnUse', x: '13', y: '18', width: '85', height: '78'}, [
          ['path', {d: 'M89.6992 93.695C94.3659 97.195 101.366 94.8617 94.9492 88.445C75.6992 69.7783 79.7825 18.445 55.8659 18.445C31.9492 18.445 36.0325 69.7783 16.7825 88.445C9.78251 95.445 17.3658 97.195 22.0325 93.695C40.1159 81.445 38.9492 59.8617 55.8659 59.8617C72.7825 59.8617 71.6159 81.445 89.6992 93.695Z', fill: 'white'}],
        ]],
        ['g', {mask: 'url(#@m)'}, [
          ['g', {filter: 'url(#@f0)'}, [
            ['ellipse', {cx: '22.7873', cy: '26.8098', rx: '22.7873', ry: '26.8098', transform: 'matrix(-0.112784 0.99362 -0.99362 -0.112781 66.2473 -15.5344)', fill: '#FFE432'}],
          ]],
          ['g', {filter: 'url(#@f1)'}, [
            ['ellipse', {cx: '96.491', cy: '35.1231', rx: '29.5007', ry: '30.1492', transform: 'rotate(76.9243 96.491 35.1231)', fill: '#FC413D'}],
          ]],
          ['g', {filter: 'url(#@f2)'}, [
            ['ellipse', {cx: '9.02988', cy: '41.6647', rx: '30.832', ry: '39.9417', transform: 'rotate(74.1257 9.02988 41.6647)', fill: '#00B95C'}],
          ]],
          ['g', {filter: 'url(#@f3)'}, [
            ['ellipse', {cx: '11.2212', cy: '42.8915', rx: '30.22', ry: '33.2695', transform: 'rotate(45.6065 11.2212 42.8915)', fill: '#00B95C'}],
          ]],
          ['g', {filter: 'url(#@f4)'}, [
            ['ellipse', {cx: '75.7546', cy: '104.822', rx: '29.0177', ry: '27.943', transform: 'rotate(76.9243 75.7546 104.822)', fill: '#3186FF'}],
          ]],
          ['g', {filter: 'url(#@f5)'}, [
            ['ellipse', {cx: '33.5661', cy: '35.4043', rx: '33.5661', ry: '35.4043', transform: 'matrix(-0.409539 0.912293 -0.912294 -0.409537 101.25 -15.1674)', fill: '#FBBC04'}],
          ]],
          ['g', {filter: 'url(#@f6)'}, [
            ['path', {d: 'M2.56802 149.695C-15.8116 142.48 15.5987 83.1163 23.4093 63.2203C31.22 43.3244 52.4514 33.0447 70.831 40.26C89.2107 47.4753 110.996 87.2162 103.185 107.112C95.3742 127.008 20.9477 156.91 2.56802 149.695Z', fill: '#3186FF'}],
          ]],
          ['g', {filter: 'url(#@f7)'}, [
            ['path', {d: 'M113.934 75.8079C109.013 81.5509 96.1724 78.6224 85.253 69.2667C74.3335 59.911 69.4704 47.6711 74.391 41.928C79.3116 36.185 92.1525 39.1136 103.072 48.4692C113.991 57.8249 118.855 70.0648 113.934 75.8079Z', fill: '#749BFF'}],
          ]],
          ['g', {filter: 'url(#@f8)'}, [
            ['ellipse', {cx: '92.611', cy: '23.7962', rx: '44.2411', ry: '27.5016', transform: 'rotate(34.0763 92.611 23.7962)', fill: '#FC413D'}],
          ]],
          ['g', {filter: 'url(#@f9)'}, [
            ['ellipse', {cx: '23.4949', cy: '29.5887', rx: '23.7071', ry: '13.7869', transform: 'rotate(112.516 23.4949 29.5887)', fill: '#FFEE48'}],
          ]],
        ]],
      ]],
      ['defs', {}, [
        ['filter', {id: '@f0', x: '2.49348', y: '-26.5423', width: '69.0899', height: '61.2525', filterUnits: 'userSpaceOnUse', 'color-interpolation-filters': 'sRGB'}, [
          ['feGaussianBlur', {stdDeviation: '3.89034'}],
        ]],
        ['filter', {id: '@f1', x: '28.7524', y: '-32.0333', width: '135.477', height: '134.313', filterUnits: 'userSpaceOnUse', 'color-interpolation-filters': 'sRGB'}, [
          ['feGaussianBlur', {stdDeviation: '18.8078'}],
        ]],
        ['filter', {id: '@f2', x: '-62.2884', y: '-21.9253', width: '142.637', height: '127.18', filterUnits: 'userSpaceOnUse', 'color-interpolation-filters': 'sRGB'}, [
          ['feGaussianBlur', {stdDeviation: '15.9884'}],
        ]],
        ['filter', {id: '@f3', x: '-52.5697', y: '-20.8346', width: '127.582', height: '127.452', filterUnits: 'userSpaceOnUse', 'color-interpolation-filters': 'sRGB'}, [
          ['feGaussianBlur', {stdDeviation: '15.9884'}],
        ]],
        ['filter', {id: '@f4', x: '17.3619', y: '45.4646', width: '116.786', height: '118.715', filterUnits: 'userSpaceOnUse', 'color-interpolation-filters': 'sRGB'}, [
          ['feGaussianBlur', {stdDeviation: '15.1937'}],
        ]],
        ['filter', {id: '@f5', x: '-7.44765', y: '-60.4737', width: '125.303', height: '122.858', filterUnits: 'userSpaceOnUse', 'color-interpolation-filters': 'sRGB'}, [
          ['feGaussianBlur', {stdDeviation: '13.7698'}],
        ]],
        ['filter', {id: '@f6', x: '-27.7086', y: '13.3597', width: '157.119', height: '162.029', filterUnits: 'userSpaceOnUse', 'color-interpolation-filters': 'sRGB'}, [
          ['feGaussianBlur', {stdDeviation: '12.297'}],
        ]],
        ['filter', {id: '@f7', x: '50.4638', y: '16.981', width: '87.3973', height: '83.7738', filterUnits: 'userSpaceOnUse', 'color-interpolation-filters': 'sRGB'}, [
          ['feGaussianBlur', {stdDeviation: '11.0036'}],
        ]],
        ['filter', {id: '@f8', x: '34.2604', y: '-28.457', width: '116.701', height: '104.506', filterUnits: 'userSpaceOnUse', 'color-interpolation-filters': 'sRGB'}, [
          ['feGaussianBlur', {stdDeviation: '9.29385'}],
        ]],
        ['filter', {id: '@f9', x: '-15.1522', y: '-15.9493', width: '77.2941', height: '91.076', filterUnits: 'userSpaceOnUse', 'color-interpolation-filters': 'sRGB'}, [
          ['feGaussianBlur', {stdDeviation: '11.5027'}],
        ]],
      ]],
    ],
  },
  opencode: {
    viewBox: '96 96 320 320',
    nodes: [
      ['path', {d: 'M320 224V352H192V224H320Z', fill: 'ink', 'fill-opacity': 'soft'}],
      ['path', {d: 'M384 416H128V96H384V416ZM320 160H192V352H320V160Z', fill: 'ink', 'fill-rule': 'evenodd'}],
    ],
  },
  grok: {
    viewBox: '0 0 24 24',
    nodes: [
      ['path', {d: 'M9.27 15.29l7.978-5.897c.391-.29.95-.177 1.137.272.98 2.369.542 5.215-1.41 7.169-1.951 1.954-4.667 2.382-7.149 1.406l-2.711 1.257c3.889 2.661 8.611 2.003 11.562-.953 2.341-2.344 3.066-5.539 2.388-8.42l.006.007c-.983-4.232.242-5.924 2.75-9.383.06-.082.12-.164.179-.248l-3.301 3.305v-.01L9.267 15.292M7.623 16.723c-2.792-2.67-2.31-6.801.071-9.184 1.761-1.763 4.647-2.483 7.166-1.425l2.705-1.25a7.808 7.808 0 00-1.829-1A8.975 8.975 0 005.984 5.83c-2.533 2.536-3.33 6.436-1.962 9.764 1.022 2.487-.653 4.246-2.34 6.022-.599.63-1.199 1.259-1.682 1.925l7.62-6.815', fill: 'ink', 'fill-rule': 'evenodd'}],
    ],
  },
  copilot: {
    viewBox: '0 0 24 24',
    nodes: [
      ['path', {d: 'M23.922 16.997C23.061 18.492 18.063 22.02 12 22.02 5.937 22.02.939 18.492.078 16.997A.641.641 0 0 1 0 16.741v-2.869a.883.883 0 0 1 .053-.22c.372-.935 1.347-2.292 2.605-2.656.167-.429.414-1.055.644-1.517a10.098 10.098 0 0 1-.052-1.086c0-1.331.282-2.499 1.132-3.368.397-.406.89-.717 1.474-.952C7.255 2.937 9.248 1.98 11.978 1.98c2.731 0 4.767.957 6.166 2.093.584.235 1.077.546 1.474.952.85.869 1.132 2.037 1.132 3.368 0 .368-.014.733-.052 1.086.23.462.477 1.088.644 1.517 1.258.364 2.233 1.721 2.605 2.656a.841.841 0 0 1 .053.22v2.869a.641.641 0 0 1-.078.256Zm-11.75-5.992h-.344a4.359 4.359 0 0 1-.355.508c-.77.947-1.918 1.492-3.508 1.492-1.725 0-2.989-.359-3.782-1.259a2.137 2.137 0 0 1-.085-.104L4 11.746v6.585c1.435.779 4.514 2.179 8 2.179 3.486 0 6.565-1.4 8-2.179v-6.585l-.098-.104s-.033.045-.085.104c-.793.9-2.057 1.259-3.782 1.259-1.59 0-2.738-.545-3.508-1.492a4.359 4.359 0 0 1-.355-.508Zm2.328 3.25c.549 0 1 .451 1 1v2c0 .549-.451 1-1 1-.549 0-1-.451-1-1v-2c0-.549.451-1 1-1Zm-5 0c.549 0 1 .451 1 1v2c0 .549-.451 1-1 1-.549 0-1-.451-1-1v-2c0-.549.451-1 1-1Zm3.313-6.185c.136 1.057.403 1.913.878 2.497.442.544 1.134.938 2.344.938 1.573 0 2.292-.337 2.657-.751.384-.435.558-1.15.558-2.361 0-1.14-.243-1.847-.705-2.319-.477-.488-1.319-.862-2.824-1.025-1.487-.161-2.192.138-2.533.529-.269.307-.437.808-.438 1.578v.021c0 .265.021.562.063.893Zm-1.626 0c.042-.331.063-.628.063-.894v-.02c-.001-.77-.169-1.271-.438-1.578-.341-.391-1.046-.69-2.533-.529-1.505.163-2.347.537-2.824 1.025-.462.472-.705 1.179-.705 2.319 0 1.211.175 1.926.558 2.361.365.414 1.084.751 2.657.751 1.21 0 1.902-.394 2.344-.938.475-.584.742-1.44.878-2.497Z', fill: 'ink'}],
    ],
  },
};
