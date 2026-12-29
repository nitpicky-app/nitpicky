// Puts one of the bundled icons (public/icons.js, loaded as a classic script) at the start of an element: use:icon={"cpu"}.
export function icon(node: HTMLElement, name: string) {
  const svg = (globalThis as any).NitpickyIcons?.element(name);
  if (svg) node.prepend(svg);
}
