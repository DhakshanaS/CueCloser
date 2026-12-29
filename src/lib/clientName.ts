/** "acme-staffing.md" is shown as "acme-staffing". */
export function clientName(file: string): string {
  return file.replace(/\.md$/, '');
}
