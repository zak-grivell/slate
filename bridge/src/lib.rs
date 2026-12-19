use blake3::{self};
use notify::{RecommendedWatcher, RecursiveMode::NonRecursive, Watcher, recommended_watcher};
use slate_shared::{Flashcard, TypstFilePath};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet, hash_map::Entry},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use thiserror::Error;
use typst::{
    Document,
    diag::{FileError, FileResult},
    foundations::{Array, Bytes, Dict, Label, Str, Value},
    introspection::MetadataElem,
    syntax::{FileId, Source, VirtualPath},
    utils::PicoStr,
};
use typst_as_lib::{
    TypstAsLibError, TypstEngine, TypstTemplateCollection, file_resolver::FileResolver,
    typst_kit_options::TypstKitFontOptions,
};
use typst_html::{HtmlDocument, HtmlNode};

// These rules are only included by the terminal reader. Without them the
// experimental HTML target silently drops ordinary Typst equations and shapes.
const TERMINAL_TEMPLATE: (&str, &str) = (
    "__slate_terminal.typ",
    r#"
#show math.equation: it => {
  show: if it.block { content => content } else { box }
  html.frame(it)
}
#show rect: html.frame
#show square: html.frame
#show circle: html.frame
#show ellipse: html.frame
#show polygon: html.frame
#show line: html.frame
#show curve: html.frame
#if "note" in sys.inputs {
  include sys.inputs.note
} else {
  for card in sys.inputs.cards {
    html.elem("div")[#card.q]
    html.elem("div")[#card.a]
  }
}
"#,
);

const REVIEW_TEMPLATE: (&str, &str) = (
    "__slate_review.typ",
    r#"
#show math.equation: equation => {
  show: if equation.block { it => it } else { box }
  let wrapper = if equation.block { "div" } else { "span" }
  html.elem(wrapper, attrs: (class: "slate-review-math"))[#html.frame(equation)]
}
#for card in sys.inputs.cards {
  html.elem("div")[#card.q]
  html.elem("div")[#card.a]
}
"#,
);

#[derive(Debug, Clone)]
pub struct CompiledDoccument {
    input_hash: blake3::Hash,
    doc: Result<HtmlDocument, TypstAsLibError>,
}

impl CompiledDoccument {
    pub fn render(&self) -> Result<String, TypstAsLibError> {
        encode_html(self.doc.as_ref().map_err(Clone::clone)?)
    }

    pub fn metadata_query(&self, s: &str) -> Result<Vec<String>, TypstAsLibError> {
        let label = Label::new(PicoStr::get(s).unwrap()).unwrap();
        let selector = typst::foundations::Selector::Label(label);

        Ok(self
            .doc
            .as_ref()
            .map_err(Clone::clone)?
            .introspector()
            .query(&selector)
            .into_iter()
            .filter_map(|elem| {
                let meta = elem.to_packed::<MetadataElem>()?;
                let s = meta.value.clone().cast::<Str>().ok()?;
                Some(s.as_str().to_owned())
            })
            .collect())
    }
}

fn encode_html(doc: &HtmlDocument) -> Result<String, TypstAsLibError> {
    typst_html::html(doc).map_err(|errors| {
        TypstAsLibError::Unspecified(
            errors
                .into_iter()
                .map(|err| err.message)
                .collect::<Vec<_>>()
                .join("\n")
                .into(),
        )
    })
}

#[derive(Debug, Error)]
pub enum FinalFileError {
    #[error("file not found: {path}")]
    NotFound {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("io error while reading {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("not typst file")]
    InvalidFileType { path: PathBuf },
}

impl FinalFileError {
    pub fn status_code(&self) -> u16 {
        match self {
            FinalFileError::NotFound { .. } => 404,
            FinalFileError::InvalidFileType { .. } => 415,

            FinalFileError::Io { source, .. } => match source.kind() {
                std::io::ErrorKind::PermissionDenied => 403,
                std::io::ErrorKind::InvalidInput
                | std::io::ErrorKind::InvalidData
                | std::io::ErrorKind::Unsupported => 400,
                std::io::ErrorKind::TimedOut => 504,
                std::io::ErrorKind::AlreadyExists => 409,
                _ => 500,
            },
        }
    }
}

fn read_typst_file(path: impl AsRef<std::path::Path>) -> Result<String, FinalFileError> {
    let path = path.as_ref();

    match path.extension().and_then(|ext| ext.to_str()) {
        Some("typ") => Ok(()),
        _ => Err(FinalFileError::InvalidFileType {
            path: path.to_path_buf(),
        }),
    }?;

    std::fs::read_to_string(path).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            FinalFileError::NotFound {
                path: path.to_path_buf(),
                source: err,
            }
        } else {
            FinalFileError::Io {
                path: path.to_path_buf(),
                source: err,
            }
        }
    })
}

pub struct TypstBridge {
    engine: TypstEngine<TypstTemplateCollection>,
    cache: HashMap<PathBuf, CompiledDoccument>,
}

impl TypstBridge {
    pub fn terminal_html(&self, path: &Path) -> Result<String, TypstAsLibError> {
        let mut inputs = Dict::new();
        inputs.insert(
            "note".into(),
            Value::Str(path.to_string_lossy().as_ref().into()),
        );
        let doc: HtmlDocument = self
            .engine
            .compile_with_input(TERMINAL_TEMPLATE.0, inputs)
            .output?;
        encode_html(&doc)
    }

    pub fn flashcards(&mut self, file: &PathBuf) -> Result<Vec<Flashcard>, String> {
        self.cards_with_template(file, REVIEW_TEMPLATE.0)
    }

    pub fn terminal_flashcards(&mut self, file: &PathBuf) -> Result<Vec<Flashcard>, String> {
        self.cards_with_template(file, TERMINAL_TEMPLATE.0)
    }

    fn cards_with_template(
        &mut self,
        file: &PathBuf,
        template: &str,
    ) -> Result<Vec<Flashcard>, String> {
        let compiled = self.compile(file).map_err(|err| err.to_string())?;
        let doc = compiled.doc.as_ref().map_err(|err| err.to_string())?;
        let label = Label::new(PicoStr::get("flashcard").unwrap()).unwrap();
        let (ids, values): (Vec<_>, Vec<_>) = doc
            .introspector()
            .query(&typst::foundations::Selector::Label(label))
            .into_iter()
            .filter_map(|element| {
                let metadata = element.to_packed::<MetadataElem>()?;
                let Value::Dict(card) = &metadata.value else {
                    return None;
                };
                let Value::Str(id) = card.get("id").ok()? else {
                    return None;
                };
                card.get("q").ok()?;
                card.get("a").ok()?;
                Some((id.as_str().to_owned(), Value::Dict(card.clone())))
            })
            .unzip();

        if ids.is_empty() {
            return Ok(Vec::new());
        }

        let tags = compiled
            .metadata_query("tag")
            .map_err(|err| err.to_string())?;
        let mut inputs = Dict::new();
        inputs.insert("cards".into(), Value::Array(Array::from_iter(values)));
        let mut rendered: HtmlDocument = self
            .engine
            .compile_with_input(template, inputs)
            .output
            .map_err(|err| err.to_string())?;
        let sides: Vec<_> = rendered
            .root
            .children
            .iter()
            .find_map(|node| match node {
                HtmlNode::Element(element) if &*element.tag.resolve() == "body" => {
                    Some(&element.children)
                }
                _ => None,
            })
            .ok_or("Review output has no HTML body")?
            .iter()
            .filter_map(|node| match node {
                HtmlNode::Element(element) if &*element.tag.resolve() == "div" => {
                    Some(element.clone())
                }
                _ => None,
            })
            .collect();

        if sides.len() != ids.len() * 2 {
            return Err("Review output is missing a card side".into());
        }

        let source = TypstFilePath(file.strip_prefix(".").unwrap_or(file).to_path_buf());
        ids.into_iter()
            .zip(sides.chunks_exact(2))
            .map(|(id, pair)| {
                let mut render_side = |side: usize| {
                    rendered.root = pair[side].clone();
                    encode_html(&rendered)
                        .map(|html| html.trim_start_matches("<!DOCTYPE html>").trim().to_owned())
                        .map_err(|err| err.to_string())
                };
                Ok(Flashcard {
                    id,
                    source: source.clone(),
                    tags: tags.clone(),
                    question_html: render_side(0)?,
                    answer_html: render_side(1)?,
                })
            })
            .collect()
    }

    pub fn compile(&mut self, file: &PathBuf) -> Result<&CompiledDoccument, FinalFileError> {
        let content = read_typst_file(file)?;

        let current_hash = blake3::hash(content.as_bytes());

        match self.cache.entry(file.clone()) {
            Entry::Vacant(entry) => Ok(entry.insert(CompiledDoccument {
                input_hash: current_hash,
                doc: self.engine.compile(file.to_string_lossy().as_ref()).output,
            })),

            Entry::Occupied(mut entry) => {
                if entry.get().input_hash != current_hash {
                    *entry.get_mut() = CompiledDoccument {
                        input_hash: current_hash,
                        doc: self.engine.compile(file.to_string_lossy().as_ref()).output,
                    };
                }

                Ok(entry.into_mut())
            }
        }
    }
}

struct SmartFileResolver {
    watcher: Arc<Mutex<RecommendedWatcher>>,
    cache: Arc<Mutex<HashMap<FileId, Vec<u8>>>>,
    watching: Arc<Mutex<HashSet<FileId>>>,
    root: PathBuf,
    local_package_root: Option<PathBuf>,
}

impl FileResolver for SmartFileResolver {
    fn resolve_binary(
        &self,
        id: FileId,
    ) -> typst::diag::FileResult<std::borrow::Cow<'_, typst::foundations::Bytes>> {
        let b = self.resolve_bytes(id)?;
        Ok(Cow::Owned(Bytes::new(b)))
    }

    fn resolve_source(
        &self,
        id: FileId,
    ) -> typst::diag::FileResult<std::borrow::Cow<'_, typst::syntax::Source>> {
        let bytes = self.resolve_bytes(id)?;
        let contents = std::str::from_utf8(&bytes).map_err(|_| FileError::InvalidUtf8)?;
        let contents = contents.trim_start_matches('\u{feff}');
        let source = Source::new(id, contents.to_owned());
        Ok(Cow::Owned(source))
    }
}

fn to_stupid_typst_id(path: PathBuf) -> FileId {
    FileId::new(None, VirtualPath::new(path)) // this is going to panic imma kms
}

pub const DEFAULT_PACKAGES_SUBDIR: &str = "typst/packages";

impl SmartFileResolver {
    fn resolve_file_id(&self, id: FileId) -> Result<PathBuf, FileError> {
        let Self {
            root,
            local_package_root,
            ..
        } = self;

        let dir: Cow<Path> = if let Some(package) = id.package() {
            let data_dir = if let Some(data_dir) = local_package_root {
                Cow::Borrowed(data_dir)
            } else if let Some(data_dir) = dirs::data_dir() {
                Cow::Owned(data_dir.join(DEFAULT_PACKAGES_SUBDIR))
            } else {
                panic!("No data dir set!");
            };
            let subdir = Path::new(package.namespace.as_str())
                .join(package.name.as_str())
                .join(package.version.to_string());
            Cow::Owned(data_dir.join(subdir))
        } else {
            Cow::Borrowed(root)
        };

        id.vpath()
            .resolve(&dir)
            .ok_or_else(|| FileError::NotFound(dir.to_path_buf()))
    }

    fn resolve_bytes(&self, id: FileId) -> FileResult<Vec<u8>> {
        // https://github.com/typst/typst/blob/16736feb13eec87eb9ca114deaeb4f7eeb7409d2/crates/typst-kit/src/package.rs#L102C16-L102C38

        let path = self.resolve_file_id(id)?;

        match self.cache.lock().unwrap().entry(id) {
            Entry::Occupied(entry) => Ok(entry.get().clone()),
            Entry::Vacant(entry) => {
                self.watch(id);

                let content =
                    std::fs::read(&path).map_err(|error| FileError::from_io(error, &path))?;

                let q = entry.insert(content);

                Ok(q.clone())
            }
        }
    }

    fn watch(&self, id: FileId) -> Option<bool> {
        let mut w = self.watching.lock().unwrap();

        if !w.contains(&id) {
            w.insert(id);

            Some(
                self.watcher
                    .lock()
                    .unwrap()
                    .watch(
                        &id.vpath()
                            .resolve(&PathBuf::from("."))
                            .expect("error with virtual"),
                        NonRecursive,
                    )
                    .is_ok(),
            )
        } else {
            None
        }
    }

    fn new(root: PathBuf) -> Self {
        let cache = Arc::new(Mutex::new(HashMap::new()));

        let c = cache.clone();
        let mut root = root.clone();

        // trailing slash is necessary for resolve function, which is, what this 'hack' does
        // https://users.rust-lang.org/t/trailing-in-paths/43166/9
        root.push("");

        let loc = Box::new(fs::canonicalize(&root).expect("could not normalise root"));

        Self {
            root,
            local_package_root: None,
            watcher: Arc::new(Mutex::new(
                recommended_watcher(move |event: Result<notify::Event, notify::Error>| {
                    let Ok(e) = event else { return };

                    let mut c = c.lock().unwrap();

                    for p in e.paths {
                        let Ok(local) = p.strip_prefix(*loc.clone()) else {
                            continue;
                        };

                        let i = to_stupid_typst_id(local.to_path_buf());

                        c.remove(&i);
                    }
                })
                .unwrap(),
            )),
            cache,
            watching: Arc::new(Mutex::new(HashSet::new())),
        }
    }
}

impl Default for TypstBridge {
    fn default() -> Self {
        TypstBridge {
            engine: TypstEngine::builder()
                .with_static_source_file_resolver([REVIEW_TEMPLATE, TERMINAL_TEMPLATE])
                .add_file_resolver(SmartFileResolver::new(PathBuf::from(".")))
                .with_package_file_resolver()
                .search_fonts_with(TypstKitFontOptions::default())
                .build(),
            cache: HashMap::new(),
        }
    }
}
