const FIELDS = "input, select, textarea, button";
let pressed: Element | null = null;
let held: { element: HTMLElement; panel: Element | null } | null = null;

const name = (element: Element) =>
  element.getAttribute("aria-label") ?? element.textContent;
const lost = () => document.activeElement === document.body;

function focusHeading(panel: Element | null) {
  const heading = panel?.querySelector<HTMLElement>("h2, h3");
  if (!heading?.isConnected) return;
  heading.tabIndex = -1;
  heading.focus({ preventScroll: true });
}

/**
 * A button that is disabled while it works loses the keyboard, and so does one whose row is gone
 * afterwards. The first gets it back; in place of the second, the heading of its panel does.
 */
function giveBack() {
  if (!held || !lost()) return;
  const { element, panel } = held;
  if (!element.isConnected) focusHeading(panel);
  else if (!element.matches(":disabled")) element.focus();
}

if (typeof document !== "undefined") {
  document.addEventListener(
    "click",
    (event) => {
      pressed =
        event.target instanceof Element ? event.target.closest("button") : null;
    },
    true,
  );
  document.addEventListener("focusin", ({ target }) => {
    if (target instanceof HTMLElement)
      held = { element: target, panel: target.closest("dialog, section") };
  });
  // Somebody who clicks beside everything gives the keyboard up on purpose.
  document.addEventListener("focusout", ({ target }) =>
    setTimeout(() => {
      const left = held?.element;
      if (left && left === target && lost() && left.isConnected)
        if (!left.matches(":disabled")) held = null;
    }),
  );
  new MutationObserver(() => {
    if (held && lost()) setTimeout(giveBack);
  }).observe(document, {
    subtree: true,
    childList: true,
    attributeFilter: ["disabled"],
  });
}

/**
 * The `ref` of a form that takes the place of the button that opened it: the keyboard goes on in
 * its first field, and with that button once the form is gone.
 */
export function editorFocus(form: HTMLFormElement | null) {
  if (!form || !lost()) return;
  const opener = pressed && name(pressed);
  const panel = form.closest("section");
  form.querySelector<HTMLElement>(FIELDS)?.focus();
  return () => {
    setTimeout(() => {
      if (!lost() || !panel) return;
      // React has made a new button by now, with the same name.
      const button = [...panel.querySelectorAll("button")].find(
        (one) => !one.disabled && name(one) === opener,
      );
      if (button) button.focus();
      else focusHeading(panel);
    });
  };
}
