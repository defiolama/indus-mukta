// Lightweight block parser for streamed and persisted chat messages.
// Every branch must consume at least one line, including malformed or partially
// streamed Markdown. A parser that stalls here blocks the entire webview.
export type MarkdownBlock =
  | { type: "heading"; level: number; text: string }
  | { type: "list"; ordered: boolean; items: string[] }
  | { type: "table"; header: string[]; rows: string[][] }
  | { type: "quote"; lines: string[] }
  | { type: "paragraph"; lines: string[] };

const HEADING = /^(#{1,6})\s+(.*)$/;
const LIST = /^\s*([-*+]|\d+[.)])\s+/;
const ORDERED = /^\s*\d+[.)]\s+/;
const TABLE_ROW = /^\s*\|.*\|\s*$/;
const TABLE_SEPARATOR = /^\s*\|\s*:?-+:?\s*(?:\|\s*:?-+:?\s*)*\|\s*$/;
const QUOTE = /^\s*>\s?/;

function parseRow(raw: string): string[] {
  return raw.trim().slice(1, -1).split("|").map(cell => cell.trim());
}

function isTableStart(lines: string[], index: number): boolean {
  return index + 1 < lines.length &&
    TABLE_ROW.test(lines[index]) &&
    TABLE_SEPARATOR.test(lines[index + 1]) &&
    parseRow(lines[index]).length === parseRow(lines[index + 1]).length;
}

function startsBlock(lines: string[], index: number): boolean {
  const line = lines[index];
  return HEADING.test(line) || LIST.test(line) || QUOTE.test(line) || isTableStart(lines, index);
}

export function parseMarkdownBlocks(value: string): MarkdownBlock[] {
  const lines = value.split(/\r\n|\n|\r/);
  const blocks: MarkdownBlock[] = [];
  let index = 0;
  while (index < lines.length) {
    const line = lines[index];
    if (!line.trim()) {
      index++;
      continue;
    }

    const heading = line.match(HEADING);
    if (heading) {
      blocks.push({ type: "heading", level: heading[1].length, text: heading[2] });
      index++;
      continue;
    }

    if (LIST.test(line)) {
      const ordered = ORDERED.test(line);
      const items: string[] = [];
      while (index < lines.length && LIST.test(lines[index])) {
        items.push(lines[index++].replace(LIST, ""));
      }
      blocks.push({ type: "list", ordered, items });
      continue;
    }

    if (isTableStart(lines, index)) {
      const header = parseRow(line);
      index += 2;
      const rows: string[][] = [];
      while (index < lines.length && TABLE_ROW.test(lines[index])) {
        rows.push(parseRow(lines[index++]));
      }
      blocks.push({ type: "table", header, rows });
      continue;
    }

    if (QUOTE.test(line)) {
      const quoteLines: string[] = [];
      while (index < lines.length && QUOTE.test(lines[index])) {
        quoteLines.push(lines[index++].replace(QUOTE, ""));
      }
      blocks.push({ type: "quote", lines: quoteLines });
      continue;
    }

    // Plain text fallback always consumes the current line. Only a *valid*
    // table header + separator starts a table; isolated pipe rows are text.
    // Incomplete streaming prefixes must never leave index unchanged.
    const paragraphLines = [lines[index++]];
    while (index < lines.length && lines[index].trim() && !startsBlock(lines, index)) {
      paragraphLines.push(lines[index++]);
    }
    blocks.push({ type: "paragraph", lines: paragraphLines });
  }
  return blocks;
}
