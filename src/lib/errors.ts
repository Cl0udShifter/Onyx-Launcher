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
          title: err.details.field ? `Campo invalido: ${err.details.field}` : "Dados invalidos",
          message: err.details.message,
        };
      case "NOT_FOUND":
        return {
          code: "NOT_FOUND",
          title: `${err.details.entity} nao encontrado`,
          message: `Registro "${err.details.id}" nao foi localizado no disco ou banco local.`,
        };
      case "CONFLICT":
        return {
          code: "CONFLICT",
          title: "Conflito de operacao",
          message: err.details.message,
        };
      case "AUTH": {
        const k = err.details.kind;
        switch (k.type) {
          case "msaCancelled":
            return {
              code: "AUTH",
              title: "Login Microsoft cancelado",
              message: "A autenticacao foi interrompida antes de concluir.",
            };
          case "deviceCodeExpired":
            return {
              code: "AUTH",
              title: "Codigo de dispositivo expirado",
              message: "O tempo limite do codigo expirou. Gere um novo codigo para continuar.",
              recovery: { type: "open_accounts", label: "Tentar novamente" },
            };
          case "invalidGrant":
            return {
              code: "AUTH",
              title: "Sessao Microsoft expirada",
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
              title: "Licenca de Minecraft nao encontrada",
              message: "Esta conta Microsoft nao possui Minecraft Java Edition. Voce pode usar modo Offline ou Demo.",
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
              title: "Modo offline necessario",
              message: err.details.message,
            };
        }
        break;
      }
      case "NETWORK":
        return {
          code: "NETWORK",
          title: err.details.status ? `Erro de rede (HTTP ${err.details.status})` : "Falha de conexao",
          message: err.details.message,
          detail: err.details.retryAfterSecs
            ? `Tente novamente em ${err.details.retryAfterSecs}s.`
            : undefined,
          recovery: { type: "retry", label: "Tentar novamente" },
        };
      case "CHECKSUM_MISMATCH":
        return {
          code: "CHECKSUM_MISMATCH",
          title: "Integridade de arquivo invalida",
          message: `O hash SHA do arquivo "${err.details.path}" nao confere com o manifesto oficial.`,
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
              title: "Runtime Java nao encontrado",
              message: err.details.message,
              recovery: { type: "install_java", major: 21, label: "Instalar Java 21" },
            };
          case "incompatibleMajor": {
            const req = k.data.required[0] ?? 21;
            return {
              code: "JAVA",
              title: `Java incompativel (encontrado Java ${k.data.found})`,
              message: `Esta versao requer Java ${k.data.required.join(" ou ")}.`,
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
              title: "Binario Java invalido",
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
          title: "Operacao cancelada",
          message: "A tarefa foi interrompida pelo usuario.",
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
    message: typeof err === "string" ? err : "Nao foi possivel completar a operacao.",
  };
}
