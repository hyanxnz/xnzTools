const files = import.meta.glob<Record<string, string>>(["../../../../locales/pt-BR/*.json", "!**/cli.json"], {
  eager: true,
  import: "default",
});
export default Object.assign({}, ...Object.values(files)) as Record<string, string>;
