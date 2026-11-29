import { SignInForm } from "./sign-in-form";

export default function SignInPage() {
  return (
    <main className="flex min-h-screen items-center justify-center px-4">
      <div className="w-full max-w-sm rounded-md border p-6">
        <h1 className="mb-1 text-lg font-semibold">Jessie Bio</h1>
        <p className="mb-5 text-sm text-muted-foreground">Sign in to build and run pipelines.</p>
        <SignInForm />
      </div>
    </main>
  );
}
