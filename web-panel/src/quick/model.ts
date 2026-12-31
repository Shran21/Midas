/** The nine digits, however they were typed; nothing for anything else. */
export function codeOf(text: string): string | null {
  const digits = text.replace(/[\s-]/g, "");
  return /^[0-9]{9}$/.test(digits) ? digits : null;
}

export const programAddress = (origin: string) => `${origin}/quick/windows`;
