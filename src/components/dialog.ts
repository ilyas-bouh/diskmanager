import { h } from "../dom";

export interface ConfirmOptions {
  title: string;
  body: Node | string;
  confirmLabel: string;
  danger?: boolean;
  /** When set, the confirm button stays disabled until this box is ticked. */
  acknowledge?: string;
}

/** Promise-based modal built on <dialog>, which handles focus trapping and Esc. */
export function confirmDialog(opts: ConfirmOptions): Promise<boolean> {
  return new Promise((resolve) => {
    const ok = h("button", { class: `btn ${opts.danger ? "btn-danger" : "btn-primary"}`, type: "button", text: opts.confirmLabel });
    const cancel = h("button", { class: "btn btn-ghost", type: "button", text: "Cancel" });
    let ack: HTMLInputElement | null = null;
    if (opts.acknowledge) {
      ack = h("input", { type: "checkbox" });
      ok.disabled = true;
      ack.addEventListener("change", () => {
        ok.disabled = !ack?.checked;
      });
    }
    const dlg = h(
      "dialog",
      { class: "modal" },
      h("h3", { text: opts.title }),
      h("div", { class: "modal-body" }, opts.body),
      ack && opts.acknowledge ? h("label", { class: "ack" }, ack, h("span", { text: opts.acknowledge })) : null,
      h("div", { class: "modal-actions" }, cancel, ok),
    );
    const done = (v: boolean): void => {
      dlg.close();
      dlg.remove();
      resolve(v);
    };
    ok.addEventListener("click", () => done(true));
    cancel.addEventListener("click", () => done(false));
    dlg.addEventListener("cancel", (e) => {
      e.preventDefault();
      done(false);
    });
    document.body.append(dlg);
    dlg.showModal();
    cancel.focus();
  });
}
