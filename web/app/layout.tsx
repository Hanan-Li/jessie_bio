import type { Metadata } from "next";
import { Geist } from "next/font/google";

import { cn } from "@/lib/utils";

import { Providers } from "./providers";
import "./globals.css";

// Geist, shadcn's "nova" font. `next/font` downloads it once at build time
// and serves it from this app, so browsers never contact Google.
const geist = Geist({ subsets: ["latin"], variable: "--font-sans" });

export const metadata: Metadata = {
  title: "Jessie Bio",
  description: "Build and run bioinformatics pipelines",
};

export default function RootLayout({ children }: LayoutProps<"/">) {
  return (
    <html lang="en" className={cn("h-full antialiased font-sans", geist.variable)}>
      <body className="min-h-full">
        <Providers>{children}</Providers>
      </body>
    </html>
  );
}
