import { vi } from 'vitest';

// jsdom не умеет показывать <dialog> и popover: поведение в браузере проверяет e2e/ui.mjs.
export function polyfillDom() {
  HTMLDialogElement.prototype.showModal ??= function () {
    this.open = true;
  };
  HTMLDialogElement.prototype.close ??= function () {
    this.open = false;
  };
  HTMLElement.prototype.showPopover ??= () => {};
  HTMLElement.prototype.hidePopover ??= () => {};
  const matches = Element.prototype.matches;
  vi.spyOn(Element.prototype, 'matches').mockImplementation(function (
    this: Element,
    selector: string,
  ) {
    return selector !== ':popover-open' && matches.call(this, selector);
  });
}
