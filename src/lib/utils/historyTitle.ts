/** Titles Rust gives recordings: "December  9, 2026 - 10:30AM" or
 *  "Recording <ts>". Those repeat the date and are not shown. */
const GENERATED_TITLE =
  /^(?:[A-Za-z]+ +\d{1,2}, \d{4} - +\d{1,2}:\d{2}[AP]M|Recording \d+)$/;

/** The title worth showing for an entry (an imported file's name), or null
 *  for recordings whose title is only their date. */
export const importedTitle = (title: string): string | null => {
  const trimmed = title.trim();
  if (!trimmed || GENERATED_TITLE.test(trimmed)) return null;
  return trimmed;
};
