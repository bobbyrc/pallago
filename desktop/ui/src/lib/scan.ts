import type { LibraryView } from "./api";

/** "412 of 1,904 files" while a scan has listed its files; the screens put it after "Looking for ROMs…". */
export const scanCounts = (view: Pick<LibraryView, "scanDone" | "scanTotal">) =>
  `${view.scanDone.toLocaleString("en-US")} of ${view.scanTotal.toLocaleString("en-US")} files`;
