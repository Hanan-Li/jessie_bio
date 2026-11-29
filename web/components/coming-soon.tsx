/**
 * An honest empty state for a place that isn't built yet (docs/UX.md §1):
 * what will be here, and what to do meanwhile.
 */
export function ComingSoon({
  title,
  what,
  meanwhile,
}: {
  title: string;
  what: string;
  meanwhile: string;
}) {
  return (
    <div>
      <h1 className="text-xl font-semibold">{title}</h1>
      <div className="mt-6 max-w-xl rounded-md border border-dashed p-6 text-sm">
        <p>{what}</p>
        <p className="mt-2 text-muted-foreground">{meanwhile}</p>
      </div>
    </div>
  );
}
