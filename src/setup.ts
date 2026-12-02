export type Product = 'retail' | 'forever';
export const products: Product[] = ['retail', 'forever'];
export function configuredProducts(retail: boolean, forever: boolean): Product[] {
  return products.filter(product => product === 'retail' ? retail : forever);
}
export function initialScreen(retail: boolean, forever: boolean): 'setup' | 'dashboard' {
  return configuredProducts(retail, forever).length ? 'dashboard' : 'setup';
}
export function selectionValid(selected: Product[], paths: Record<Product, string | null>, step: number, ready: Record<Product, boolean>): boolean {
  if (!selected.length) return false;
  if (step >= 1 && selected.some(product => !paths[product])) return false;
  return step < 2 || selected.every(product => ready[product]);
}


// Keep canonical Windows paths for filesystem operations; only simplify display
// and shell-dialog paths. Volume GUID and other device paths stay untouched.
export function displayPath(path: string): string {
  if (/^\\\\\?\\UNC\\/i.test(path)) return '\\\\' + path.slice(8);
  if (/^\\\\\?\\[a-z]:\\/i.test(path)) return path.slice(4);
  return path;
}

export function marketSelectionKey(product: Product, path: string | null, region: string, markets: (string | number)[], flags: boolean[] = []): string {
  return JSON.stringify([product, path ? displayPath(path) : null, region, [...markets].sort(), flags]);
}
