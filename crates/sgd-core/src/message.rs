use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Mensaje del socket, con los mismos campos y orden que el programa original.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Message {
    pub message: Option<String>,
    #[serde(rename = "messageFM")]
    pub sign: Option<Vec<Value>>,
    #[serde(rename = "messageCD")]
    pub upload: Option<Vec<Document>>,
    #[serde(rename = "messageVE")]
    pub check: Option<Vec<Document>>,
    #[serde(rename = "messageMR")]
    pub results: Option<Vec<UploadResult>>,
    pub sender: Option<String>,
    pub destination: Option<String>,
    pub accion: Option<String>,
    pub error: Option<String>,
    pub nr_operacion: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub(crate) struct UploadResult {
    pub message: String,
}

/// Documento de una orden. Cada orden usa solo algunos campos.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Document {
    pub url_doc: String,
    pub ruta_doc: String,
    pub remplaza_archivo: bool,
    pub ver_bloqueo: bool,
    pub tipo_firma: String,
    pub ruta_dir: String,
}

/// Lo que la web sabe de este equipo.
#[derive(Debug, Serialize)]
pub(crate) struct ComputerInfo<'a> {
    #[serde(rename = "nombrePC")]
    pub name: &'a str,
    #[serde(rename = "usuPC")]
    pub user: &'a str,
    #[serde(rename = "ipPC")]
    pub address: &'a str,
    #[serde(rename = "swFirma")]
    pub signer: &'a str,
    #[serde(rename = "rutaPrincipal")]
    pub root: &'a str,
}

/// Tipo de firma que pide el SGD.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignKind {
    /// Firma titular o por encargo.
    Holder,
    Approval,
    Advanced,
    Reception,
    Other,
}

impl SignKind {
    /// Interpreta el código del SGD.
    pub fn from_code(code: &str) -> Self {
        match code.trim() {
            "1" => Self::Holder,
            "2" => Self::Approval,
            "3" => Self::Advanced,
            "4" => Self::Reception,
            _ => Self::Other,
        }
    }

    /// Código del SGD.
    pub fn code(self) -> &'static str {
        match self {
            Self::Holder => "1",
            Self::Approval => "2",
            Self::Advanced => "3",
            Self::Reception => "4",
            Self::Other => "0",
        }
    }

    /// Lo que el SGD espera al final del nombre del documento firmado: con otro no lo encuentra.
    pub fn suffix(self) -> &'static str {
        match self {
            Self::Holder => "[NF]",
            Self::Approval => "[VF]",
            Self::Advanced => "[AF]",
            Self::Reception => "[RF]",
            Self::Other => "[F]",
        }
    }
}
