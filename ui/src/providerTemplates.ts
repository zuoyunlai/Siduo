export interface ProviderTemplate {
  key: string;
  label: string;
  id: string;
  displayName: string;
  baseUrl: string;
  apiKeyEnv: string;
  requiresAuth: boolean;
  models: Array<{ name: string; contextLimit?: number }>;
}

/** Quick-start shapes for common OpenAI-compatible providers. */
export const PROVIDER_TEMPLATES: ProviderTemplate[] = [
  {
    key: "openrouter",
    label: "OpenRouter",
    id: "openrouter",
    displayName: "OpenRouter",
    baseUrl: "https://openrouter.ai/api/v1/chat/completions",
    apiKeyEnv: "OPENROUTER_API_KEY",
    requiresAuth: true,
    models: [
      { name: "openai/gpt-4o", contextLimit: 128_000 },
      { name: "anthropic/claude-sonnet-5", contextLimit: 200_000 },
    ],
  },
  {
    key: "siliconflow",
    label: "SiliconFlow",
    id: "siliconflow",
    displayName: "SiliconFlow",
    baseUrl: "https://api.siliconflow.cn/v1/chat/completions",
    apiKeyEnv: "SILICONFLOW_API_KEY",
    requiresAuth: true,
    models: [{ name: "deepseek-ai/DeepSeek-V3", contextLimit: 65_536 }],
  },
  {
    key: "ollama",
    label: "Ollama (local)",
    id: "ollama",
    displayName: "Ollama (local)",
    baseUrl: "http://127.0.0.1:11434/v1/chat/completions",
    apiKeyEnv: "OLLAMA_API_KEY",
    requiresAuth: false,
    models: [{ name: "llama3.2" }],
  },
  {
    key: "azure-openai",
    label: "Azure OpenAI",
    id: "azure-openai",
    displayName: "Azure OpenAI",
    baseUrl:
      "https://YOUR-RESOURCE.openai.azure.com/openai/deployments/YOUR-DEPLOYMENT/chat/completions?api-version=2024-06-01",
    apiKeyEnv: "AZURE_OPENAI_API_KEY",
    requiresAuth: true,
    models: [{ name: "YOUR-DEPLOYMENT" }],
  },
];
