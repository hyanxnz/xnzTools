/** `pdf.open`: page sizes of a document, for the page organizer. Fails with `password_required` or `wrong_password`. */
export interface PdfOpenArgs {
  path: string;
  password?: string | null;
}

export interface PdfOpenResult {
  pages: PdfPage[];
  encrypted: boolean;
  title: string | null;
}

export interface PdfPage {
  /** Points (1/72 inch), as displayed: `rotation` is already applied. */
  width: number;
  height: number;
  /** Clockwise rotation stored in the file. */
  rotation: 0 | 90 | 180 | 270;
}
