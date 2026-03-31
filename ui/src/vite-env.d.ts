interface SearchPayload {
  sourceFolder: string;
  queryImages: string[];
  recursive: boolean;
  minScore: number;
  maxResults: number;
}

interface FindPicBridge {
  pickSourceFolder(): Promise<string | null>;
  pickQueryImages(): Promise<string[]>;
  runSearch(payload: SearchPayload): Promise<{
    success: boolean;
    outcome?: unknown;
    error?: string;
  }>;
  openPath(targetPath: string): Promise<boolean>;
  toFileUrl(targetPath: string): Promise<string>;
  onLog(callback: (line: string) => void): () => void;
}

interface Window {
  findpic: FindPicBridge;
}
