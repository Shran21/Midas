import { useEffect, useRef } from "react";
import type { Question } from "./copy";

/** Asks before something that cannot be taken back; closing it means no. */
export function ConfirmDialog({
  question,
  cancel,
  onAnswer,
}: {
  question: Question;
  cancel: string;
  onAnswer: (yes: boolean) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const opener = useRef<Element | null>(document.activeElement);
  const answer = useRef(false);
  useEffect(() => {
    if (!dialog.current?.open) dialog.current?.showModal();
  }, []);
  return (
    <dialog
      ref={dialog}
      className="confirm-dialog"
      aria-labelledby="tools-confirm-title"
      aria-describedby="tools-confirm-text"
      onClose={() => {
        const target = opener.current;
        onAnswer(answer.current);
        if (target instanceof HTMLElement && target.isConnected) target.focus();
      }}
    >
      <h2 id="tools-confirm-title">{question.title}</h2>
      <p id="tools-confirm-text">{question.text}</p>
      <div className="dialog-actions">
        <button
          type="button"
          className="button secondary"
          onClick={() => dialog.current?.close()}
        >
          {cancel}
        </button>
        <button
          type="button"
          className="button danger"
          onClick={() => {
            answer.current = true;
            dialog.current?.close();
          }}
        >
          {question.action}
        </button>
      </div>
    </dialog>
  );
}
