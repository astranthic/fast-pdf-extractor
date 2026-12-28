/** The bytes of a PDF. A `File` from a form, a `fetch` response and a Node.js `Buffer` all work. */
export type Source =
  | ArrayBufferView
  | ArrayBufferLike
  | { arrayBuffer(): Promise<ArrayBuffer> };

export interface Document {
  /** All text; pages are separated by form feeds (`"\f"`). */
  text: string;
  /** The text of each page. */
  pages: string[];
  pageCount: number;
  /** With `{ markdown: true }`: headings, lists and tables as Markdown. */
  markdown?: string;
}

export interface Options {
  /** Also give the document as Markdown. */
  markdown?: boolean;
}

export interface Table {
  /** Page number, from 1. */
  page: number;
  label: string;
  caption: string;
  /** x0, y0, x1, y1 in points. */
  bbox: [number, number, number, number];
  /** How many rows at the top are headings. */
  header: number;
  rows: string[][];
}

/** The PDF could not be read. */
export class PDFError extends Error {}

/** Reads the text of a PDF. Rejects with `PDFError` if it is not a readable PDF. */
export function extract(source: Source, options?: Options): Promise<Document>;

/** Finds the tables, with a caption such as "Table 3" or without (then `label` and `caption` are empty). */
export function tables(source: Source): Promise<Table[]>;
