import type { CoreError } from "./bindings";

export type RecoveryAction =
  | { type: "install_java"; major: number; label: string }
  | { type: "open_accounts"; label: string }
  | { type: "open_java"; label: string }
  | { type: "retry"; label: string };

export interface ParsedCoreError {
  code: string;
  title: string;
  message: string;
  detail?: string;
  recovery?: RecoveryAction;
}

function isCoreError(value: unknown): value is CoreError {
  return (
    typeof value === "object" &&
    value !== null &&
    "code" in value &&
    typeof (value as { code: unknown }).code === "string"
  );
}

export function normalizeCoreError(err: unknown): ParsedCoreError {
  if (isCoreError(err)) {
    switch (err.code) {
      case "VALIDATION":
        return {
          code: "VALIDATION",
          title: err.details.field ? `Campo inválido: ${err.details.field}` : "Dados inválidos",
          message: err.details.message,
        };
      case "NOT_FOUND":
        return {
          code: "NOT_FOUND",
          title: `${err.details.entity} não encontrado`,
          message: `Registro "${err.details.id}" não foi localizado no disco ou banco local.`,
        };
      case "CONFLICT":
        return {
          code: "CONFLICT",
          title: "Conflito de operação",
          message: err.details.message,
        };
      case "AUTH": {
        const k = err.details.kind;
        switch (k.type) {
          case "msaCancelled":
            return {
              code: "AUTH",
              title: "Login Microsoft cancelado",
              message: "A autenticação foi interrompida antes de concluir.",
            };
          case "deviceCodeExpired":
            return {
              code: "AUTH",
              title: "Código de dispositivo expirado",
              message: "O tempo limite do código expirou. Gere um novo código para continuar.",
              recovery: { type: "open_accounts", label: "Tentar novamente" },
            };
          case "invalidGrant":
            return {
              code: "AUTH",
              title: "Sessão Microsoft expirada",
              message: "Reautentique sua conta Microsoft para renovar o token.",
              recovery: { type: "open_accounts", label: "Abrir Contas" },
            };
          case "xErr":
            return {
              code: "AUTH",
              title: `Erro Xbox Live (${k.data.code ?? "desconhecido"})`,
              message: err.details.message,
              recovery: { type: "open_accounts", label: "Verificar Conta" },
            };
          case "noEntitlement":
            return {
              code: "AUTH",
              title: "Licença de Minecraft não encontrada",
              message: "Esta conta Microsoft não possui Minecraft Java Edition. Você pode usar modo Offline ou Demo.",
              recovery: { type: "open_accounts", label: "Gerenciar Contas" },
            };
          case "profileNotFound":
            return {
              code: "AUTH",
              title: "Perfil Minecraft ausente",
              message: "Crie seu nome de jogador no site oficial do Minecraft antes de iniciar.",
            };
          case "offlineFallback":
            return {
              code: "AUTH",
              title: "Modo offline necessário",
              message: err.details.message,
            };
        }
        break;
      }
      case "NETWORK":
        return {
          code: "NETWORK",
          title: err.details.status ? `Erro de rede (HTTP ${err.details.status})` : "Falha de conexão",
          message: err.details.message,
          detail: err.details.retryAfterSecs
            ? `Tente novamente em ${err.details.retryAfterSecs}s.`
            : undefined,
          recovery: { type: "retry", label: "Tentar novamente" },
        };
      case "CHECKSUM_MISMATCH":
        return {
          code: "CHECKSUM_MISMATCH",
          title: "Integridade de arquivo inválida",
          message: `O hash SHA do arquivo "${err.details.path}" não confere com o manifesto oficial.`,
          detail: `Esperado: ${err.details.expected.slice(0, 12)}... | Obtido: ${err.details.actual.slice(0, 12)}...`,
          recovery: { type: "retry", label: "Baixar novamente" },
        };
      case "STORAGE":
        return {
          code: "STORAGE",
          title: "Erro de armazenamento local",
          message: err.details.message,
        };
      case "JAVA": {
        const k = err.details.kind;
        switch (k.type) {
          case "notFound":
            return {
              code: "JAVA",
              title: "Runtime Java não encontrado",
              message: err.details.message,
              recovery: { type: "install_java", major: 21, label: "Instalar Java 21" },
            };
          case "incompatibleMajor": {
            const req = k.data.required[0] ?? 21;
            return {
              code: "JAVA",
              title: `Java incompatível (encontrado Java ${k.data.found})`,
              message: `Esta versão requer Java ${k.data.required.join(" ou ")}.`,
              recovery: { type: "install_java", major: req, label: `Instalar Java ${req}` },
            };
          }
          case "validationTimeout":
            return {
              code: "JAVA",
              title: "Tempo esgotado ao validar Java",
              message: err.details.message,
              recovery: { type: "open_java", label: "Abrir Java" },
            };
          case "invalidBinary":
            return {
              code: "JAVA",
              title: "Binário Java inválido",
              message: err.details.message,
              recovery: { type: "open_java", label: "Configurar Java" },
            };
        }
        break;
      }
      case "LAUNCH":
        return {
          code: "LAUNCH",
          title: `Falha ao iniciar (${err.details.step})`,
          message: err.details.message,
          detail:
            err.details.exitCode !== null && err.details.exitCode !== undefined
              ? `Exit code: ${err.details.exitCode}`
              : undefined,
        };
      case "CANCELLED":
        return {
          code: "CANCELLED",
          title: "Operação cancelada",
          message: "A tarefa foi interrompida pelo usuário.",
        };
    }
  }

  if (err instanceof Error) {
    return {
      code: "UNKNOWN",
      title: "Erro inesperado",
      message: err.message,
    };
  }

  return {
    code: "UNKNOWN",
    title: "Erro inesperado",
    message: typeof err === "string" ? err : "Não foi possível completar a operação.",
  };
}
