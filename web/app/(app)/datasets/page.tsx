import { ComingSoon } from "@/components/coming-soon";

export default function DatasetsPage() {
  return (
    <ComingSoon
      title="Datasets"
      what="The samples and files registered on each compute environment, and the runs that used them."
      meanwhile="Not built yet. Register a dataset with scripts/register-dataset.sh."
    />
  );
}
