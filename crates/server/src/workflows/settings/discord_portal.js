// Fixed interaction with the developer portal. Only the newly issued bot
// credential can cross this boundary, never cookies, storage or page text.
(function discordPortal({phase, app, started, words}) {
  if (window !== window.top || location.origin !== 'https://discord.com') return {state: 'wait'};
  const path = location.pathname.replace(/\/$/, '');
  const shown = el => el.getClientRects().length && getComputedStyle(el).visibility !== 'hidden';
  const all = (root, selector) => [...root.querySelectorAll(selector)].filter(shown);
  const one = list => list.length === 1 ? list[0] : null;
  const norm = s => s.trim().replace(/\s+/g, ' ').toLowerCase();
  const buttons = (root, labels) => all(root, 'button,[role="button"]').filter(el =>
    !el.disabled && el.getAttribute('aria-disabled') !== 'true' &&
    labels.some(label => norm(label) === norm(el.innerText || el.getAttribute('aria-label') || '')));
  const button = (root, labels) => one(buttons(root, labels));
  const dialog = one(all(document, 'dialog[open],[role="dialog"],[aria-modal="true"],[role="alertdialog"]'));
  if (path === '/developers/applications' && phase === 'start' && !dialog) {
    const create = button(document, words.new);
    if (!create) return {state: 'wait'};
    create.click();
    return {state: 'form'};
  }
  if (path === '/developers/applications' && phase === 'form' && dialog) {
    const input = one(all(dialog, 'input[type="text"],input:not([type])'));
    if (!input || input.disabled || input.readOnly) return {state: 'wait'};
    if (!input.value) {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, 'Clone Studio');
      input.dispatchEvent(new Event('input', {bubbles: true}));
      return {state: 'terms'};
    }
    return {state: 'terms'};
  }
  if (path === '/developers/applications' && phase === 'terms' && dialog) {
    // Discord's terms belong to the user. Never check a box on their behalf.
    const consent = one([...dialog.querySelectorAll('input[type="checkbox"],[role="checkbox"]')]);
    const submit = button(dialog, words.create);
    if (consent && (consent.checked || consent.getAttribute('aria-checked') === 'true') && submit) {
      submit.click();
      return {state: 'submitted'};
    }
  }
  const route = path.match(/^\/developers\/applications\/(\d{15,22})(?:\/(information|bot))?$/);
  if (!route || (app && app !== route[1])) return {state: 'wait'};
  if (!app && (phase === 'submitted' || phase === 'terms')) {
    // Discord snowflakes encode creation time. Never start token generation
    // on an existing app reached through an unrelated navigation.
    const created = Number(BigInt(route[1]) >> 22n) + 1420070400000;
    if (created < started || created > Date.now() + 30000) return {state: 'wait'};
    return {state: 'created', app: route[1]};
  }
  if (!app) return {state: 'wait'};
  if (phase === 'created' && route[2] !== 'bot' && !dialog) {
    const link = one(all(document, 'a[href]').filter(a =>
      a.href === location.origin + '/developers/applications/' + app + '/bot'));
    if (link) link.click();
    else location.assign('/developers/applications/' + app + '/bot');
    return {state: 'opening'};
  }
  if (route[2] !== 'bot') return {state: 'wait'};
  // The token is displayed once, next to its copy button. Bind it to the
  // application ID so an unrelated secret cannot become a bot credential.
  for (const copy of buttons(dialog || document, words.copy)) {
    const container = copy.closest('[class*="token" i]') || copy.parentElement?.parentElement;
    if (!container) continue;
    const candidates = [container.innerText, ...all(container, 'input[readonly]').map(el => el.value)];
    for (const text of candidates) {
      const match = text?.match(/(?:^|\s)([\w-]{20,32}\.[\w-]{5,10}\.[\w-]{20,120})(?=\s|$)/);
      if (match && match[1].split('.')[0] === btoa(app).replace(/=+$/, '')) {
        return {state: 'issued', token: match[1]};
      }
    }
  }
  if ((phase === 'created' || phase === 'opening') && !dialog) {
    const reset = button(document, words.reset);
    // Opening the generation dialog is safe only after our own submission.
    if (!reset) return {state: 'wait'};
    if (words.fresh) reset.click();
    return {state: 'authorize'};
  }
  return {state: 'wait'};
})
