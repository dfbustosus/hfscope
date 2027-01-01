use serde::{
    de::{
        self, value::MapAccessDeserializer, DeserializeSeed, IgnoredAny, MapAccess, SeqAccess,
        Visitor,
    },
    Deserialize, Deserializer,
};
use std::{borrow::Cow, fmt, io, marker::PhantomData};
use url::Url;

const MAX_DESCRIPTOR: usize = 4096;
const MAX_SEGMENT: usize = 255;
pub(super) const MAX_METADATA: usize = 4 * 1024 * 1024;

/// One `hf://OWNER/REPO[@REV]/path.safetensors` descriptor, not an arbitrary URL.
/// The entire input is limited to 4096 bytes and each component to 255 bytes.
/// Components use ASCII letters, digits, `.`, `_` and `-`; `.` and `..` alone
/// are forbidden. The revision is one component and defaults to `main`.
#[derive(Debug)]
pub struct HubFile {
    owner: String,
    repo: String,
    rev: String,
    path: String,
}

#[derive(Debug)]
pub(super) struct Resolved {
    pub(super) commit: String,
    pub(super) size: u64,
}

impl HubFile {
    pub fn parse(input: &str) -> io::Result<Self> {
        let invalid = || io::Error::new(io::ErrorKind::InvalidInput, "invalid Hub file descriptor");
        if input.len() > MAX_DESCRIPTOR {
            return Err(invalid());
        }
        let rest = input.strip_prefix("hf://").ok_or_else(invalid)?;
        let (owner, rest) = rest.split_once('/').ok_or_else(invalid)?;
        let (repo_rev, path) = rest.split_once('/').ok_or_else(invalid)?;
        let (repo, rev) = repo_rev.split_once('@').unwrap_or((repo_rev, "main"));
        if ![owner, repo, rev]
            .into_iter()
            .chain(path.split('/'))
            .all(valid_segment)
            || !path.ends_with(".safetensors")
        {
            return Err(invalid());
        }
        Ok(Self {
            owner: owner.into(),
            repo: repo.into(),
            rev: rev.into(),
            path: path.into(),
        })
    }

    pub(super) fn metadata_url(&self, base: &Url) -> Url {
        let mut url = base.clone();
        url.path_segments_mut()
            .expect("trusted Hub origin")
            .clear()
            .extend([
                "api",
                "models",
                &self.owner,
                &self.repo,
                "revision",
                &self.rev,
            ]);
        url.query_pairs_mut().append_pair("blobs", "true");
        url
    }

    pub(super) fn resolve(&self, bytes: &[u8]) -> io::Result<Resolved> {
        let invalid =
            || io::Error::new(io::ErrorKind::InvalidData, "invalid Hub revision metadata");
        if bytes.len() > MAX_METADATA {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Hub metadata exceeds byte limit",
            ));
        }
        // IgnoredAny can skip string bytes without checking their encoding.
        let text = std::str::from_utf8(bytes).map_err(|_| invalid())?;
        let mut json = serde_json::Deserializer::from_str(text);
        let resolved = (&mut json)
            .deserialize_map(Revision(self))
            .map_err(|_| invalid())?;
        json.end().map_err(|_| invalid())?;
        Ok(resolved)
    }

    pub(super) fn artifact_url(&self, base: &Url, resolved: &Resolved) -> Url {
        let mut url = base.clone();
        url.path_segments_mut()
            .expect("trusted Hub origin")
            .clear()
            .extend([self.owner.as_str(), &self.repo, "resolve", &resolved.commit])
            .extend(self.path.split('/'));
        url
    }
}

fn valid_segment(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_SEGMENT
        && !matches!(s, "." | "..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn full_oid(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

#[derive(Deserialize)]
#[serde(field_identifier, rename_all = "lowercase")]
enum Field {
    Id,
    Sha,
    Siblings,
    #[serde(other)]
    Other,
}

/// Scan the root object once, regardless of field order. Don't build a JSON
/// value tree (which could also collapse duplicate fields before validation).
struct Revision<'a>(&'a HubFile);

impl<'de> Visitor<'de> for Revision<'_> {
    type Value = Resolved;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Hub revision metadata")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Resolved, A::Error> {
        let file = self.0;
        let (mut seen_id, mut commit, mut size) = (false, None, None);
        while let Some(key) = map.next_key()? {
            match key {
                Field::Id if !seen_id => {
                    let id: String = map.next_value()?;
                    if id.split_once('/') != Some((&file.owner, &file.repo)) {
                        return Err(de::Error::custom("repo mismatch"));
                    }
                    seen_id = true;
                }
                Field::Sha if commit.is_none() => {
                    let mut sha: String = map.next_value()?;
                    if !full_oid(&sha)
                        || (full_oid(&file.rev) && !file.rev.eq_ignore_ascii_case(&sha))
                    {
                        return Err(de::Error::custom("invalid commit"));
                    }
                    sha.make_ascii_lowercase();
                    commit = Some(sha);
                }
                Field::Siblings if size.is_none() => {
                    size = Some(map.next_value_seed(SelectSibling(&file.path))?);
                }
                Field::Other => {
                    map.next_value::<IgnoredAny>()?;
                }
                _ => return Err(de::Error::custom("duplicate metadata field")),
            }
        }
        if !seen_id {
            return Err(de::Error::missing_field("id"));
        }
        Ok(Resolved {
            commit: commit.ok_or_else(|| de::Error::missing_field("sha"))?,
            size: size.ok_or_else(|| de::Error::missing_field("siblings"))?,
        })
    }
}

#[derive(Deserialize)]
struct Sibling<'a> {
    #[serde(borrow)]
    rfilename: Cow<'a, str>,
    size: Option<u64>,
    lfs: Option<Object<Lfs>>,
}

#[derive(Deserialize)]
struct Lfs {
    size: Option<u64>,
}

// Serde derives also accept positional arrays as structs. Require an actual
// JSON object before delegating the named-field and duplicate checks.
struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Fields<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for Fields<T> {
            type Value = Object<T>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a metadata object")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(Object)
            }
        }
        deserializer.deserialize_map(Fields(PhantomData))
    }
}

struct SelectSibling<'a>(&'a str);

impl<'de> DeserializeSeed<'de> for SelectSibling<'_> {
    type Value = u64;

    fn deserialize<D: Deserializer<'de>>(self, de: D) -> Result<u64, D::Error> {
        de.deserialize_seq(self)
    }
}

impl<'de> Visitor<'de> for SelectSibling<'_> {
    type Value = u64;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an array of siblings")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<u64, A::Error> {
        let mut selected = None;
        while let Some(Object(s)) = seq.next_element::<Object<Sibling>>()? {
            if s.rfilename == self.0 {
                let size = s.size.ok_or_else(|| de::Error::missing_field("size"))?;
                if s.lfs.and_then(|lfs| lfs.0.size).is_some_and(|n| n != size) {
                    return Err(de::Error::custom("conflicting file sizes"));
                }
                if selected.replace(size).is_some() {
                    return Err(de::Error::custom("duplicate selected sibling"));
                }
            }
        }
        selected.ok_or_else(|| de::Error::custom("missing selected sibling"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
    const NAME: &str = "sub/part-01.safetensors";

    fn file() -> HubFile {
        HubFile::parse("hf://Team_1/model.v2@Release-1/sub/part-01.safetensors").unwrap()
    }

    fn body(entries: &str) -> String {
        format!(r#"{{"id":"Team_1/model.v2","sha":"{SHA}","siblings":[{entries}]}}"#)
    }

    fn entry(size: u64) -> String {
        format!(r#"{{"rfilename":"{NAME}","size":{size}}}"#)
    }

    #[test]
    fn nested_path_pinned_to_selected_commit_and_size() {
        let base = Url::parse("http://localhost:7351").unwrap();
        let file = file();
        assert_eq!(
            file.metadata_url(&base).as_str(),
            "http://localhost:7351/api/models/Team_1/model.v2/revision/Release-1?blobs=true"
        );
        // Field and entry order must not affect which object's size is used.
        let json = format!(
            r#"{{"siblings":[{{"rfilename":"notes"}},{{"size":42,"lfs":{{"size":42}},"rfilename":"{NAME}"}},{{"rfilename":"part-01.safetensors","size":7}}],"sha":"{SHA}","extras":{{"size":99}},"id":"Team_1/model.v2"}}"#
        );
        let resolved = file.resolve(json.as_bytes()).unwrap();
        assert_eq!(resolved.commit, SHA);
        assert_eq!(resolved.size, 42);
        assert_eq!(
            file.artifact_url(&base, &resolved).as_str(),
            format!("http://localhost:7351/Team_1/model.v2/resolve/{SHA}/{NAME}")
        );
        let default_url = HubFile::parse("hf://a/b/f.safetensors")
            .unwrap()
            .metadata_url(&base);
        assert_eq!(default_url.path(), "/api/models/a/b/revision/main");
        assert_eq!(default_url.query(), Some("blobs=true"));
    }

    #[test]
    fn rejects_invalid_descriptor_without_url_normalization() {
        for input in [
            "a/b/f.safetensors",
            "https://a/b/f.safetensors",
            "HF://a/b/f.safetensors",
            "hf:////a/b/f.safetensors",
            "hf:///b/f.safetensors",
            "hf://a//f.safetensors",
            "hf://a/b",
            "hf://a/b/",
            "hf://a/b//f.safetensors",
            "hf://a/b/../f.safetensors",
            "hf://a/b/./f.safetensors",
            "hf://./b/f.safetensors",
            "hf://a/../f.safetensors",
            "hf://a/b@./f.safetensors",
            "hf://a/b@../f.safetensors",
            "hf://a/b@/f.safetensors",
            "hf://a/@rev/f.safetensors",
            "hf://a/b@r@v/f.safetensors",
            "hf://user@a/b/f.safetensors",
            "hf://user:pw@a/b/f.safetensors",
            "hf://a:80/b/f.safetensors",
            "hf://a/b/r@v/f.safetensors",
            "hf://a/b@r%2fv/f.safetensors",
            "hf://a/b/%2e%2e/f.safetensors",
            "hf://a/b/x\\y/f.safetensors",
            "hf://a/b/f.safetensors?x",
            "hf://a/b/f.safetensors#x",
            "hf://a/b?q/f.safetensors",
            "hf://a/répo/f.safetensors",
            "hf://a/b/x y/f.safetensors",
            "hf://a/b/\0/f.safetensors",
            "hf://a/b/f.safetensors/",
            "hf://a/b/f.bin",
            "hf://a/b/f.SAFETENSORS",
        ] {
            assert!(HubFile::parse(input).is_err(), "accepted {input:?}");
        }
    }

    #[test]
    fn inclusive_segment_and_descriptor_limits() {
        for (n, ok) in [(255, true), (256, false)] {
            let s = "x".repeat(n);
            for input in [
                format!("hf://{s}/repo/f.safetensors"),
                format!("hf://a/{s}/f.safetensors"),
                format!("hf://a/b@{s}/f.safetensors"),
                format!("hf://a/b/{s}/f.safetensors"),
            ] {
                assert_eq!(HubFile::parse(&input).is_ok(), ok);
            }
        }
        let mut path = format!("hf://a/b/{}", "x/".repeat(2000));
        path.push_str(&"f".repeat(4096 - path.len() - ".safetensors".len()));
        path.push_str(".safetensors");
        assert!(HubFile::parse(&path).is_ok());
        path.insert(9, 'x');
        assert!(HubFile::parse(&path).is_err());
    }

    #[test]
    fn full_oid_revision_must_match_for_both_lengths() {
        for oid in [SHA.to_owned(), "ef".repeat(32)] {
            let file = HubFile::parse(&format!(
                "hf://Team_1/model.v2@{}/{NAME}",
                oid.to_ascii_uppercase()
            ))
            .unwrap();
            let input = body(&entry(0));
            let resolved = file.resolve(input.replace(SHA, &oid).as_bytes()).unwrap();
            assert_eq!(resolved.size, 0);
            assert!(resolved.commit.eq_ignore_ascii_case(&oid));
            assert!(file
                .resolve(input.replace(SHA, &"0".repeat(oid.len())).as_bytes())
                .is_err());
        }
    }

    #[test]
    fn rejects_missing_ambiguous_and_conflicting_top_level_metadata() {
        let file = file();
        let good = body(&entry(0));
        for bad in [
            good.replace("Team_1", "team_1"),
            good.replace("\"id\"", "\"modelId\""),
            good.replace("\"sha\"", "\"other\""),
            good.replace("\"siblings\"", "\"other\""),
            good.replace(SHA, "v1"),
            good.replace(SHA, &"g".repeat(40)),
            good.replace(SHA, &"e".repeat(63)),
            good.replace("\"id\":", r#""id":"Team_1/model.v2","id":"#),
            good.replace("\"sha\":", &format!(r#""sha":"{SHA}","sha":"#)),
            good.replace(
                "\"siblings\":",
                &format!(r#""siblings":[{}],"siblings":"#, entry(0)),
            ),
            format!("{good} []"),
            format!(r#"["Team_1/model.v2","{SHA}",[{}]]"#, entry(0)),
        ] {
            assert!(file.resolve(bad.as_bytes()).is_err(), "accepted {bad}");
        }
    }

    #[test]
    fn selects_only_one_exact_name_with_its_own_integer_size() {
        let file = file();
        let good = entry(u64::MAX);
        assert_eq!(file.resolve(body(&good).as_bytes()).unwrap().size, u64::MAX);
        for entries in [
            String::new(),
            good.replace(NAME, "part-01.safetensors"),
            format!("{good},{good}"),
            format!(r#"{{"rfilename":"{NAME}"}},{{"rfilename":"other","size":5}}"#),
            format!(r#"{{"size":9,"rfilename":"other","rfilename":"{NAME}"}}"#),
            format!(r#"{{"rfilename":"{NAME}","size":5,"size":5}}"#),
            format!(r#"["{NAME}",99]"#),
            format!(r#"{{"rfilename":"{NAME}","lfs":{{"size":5}}}}"#),
            format!(r#"{{"rfilename":"{NAME}","size":4,"lfs":{{"size":5}}}}"#),
            format!(r#"{{"size":99}},{good}"#),
        ] {
            assert!(
                file.resolve(body(&entries).as_bytes()).is_err(),
                "accepted {entries}"
            );
        }
        for value in ["null", "-1", "1.5", "18446744073709551616", "\"9\"", "true"] {
            assert!(file
                .resolve(body(&good.replace(&u64::MAX.to_string(), value)).as_bytes())
                .is_err());
        }
    }

    #[test]
    fn metadata_byte_limit_and_sanitized_errors() {
        let mut bytes = body(&entry(11)).into_bytes();
        bytes.resize(4 * 1024 * 1024, b' ');
        assert_eq!(file().resolve(&bytes).unwrap().size, 11);
        bytes.push(b' ');
        assert!(file().resolve(&bytes).is_err());
        let error = file()
            .resolve(br#"{"id":{"private-marker":9}}"#)
            .unwrap_err();
        assert!(!format!("{error:?}").contains("private-marker"));
        let error = HubFile::parse("hf://private-marker?secret").unwrap_err();
        assert!(!format!("{error:?}").contains("private-marker"));
    }

    #[test]
    fn rejects_non_utf8_json_even_in_an_ignored_string() {
        let mut bytes = body(&entry(0)).into_bytes();
        bytes.pop();
        bytes.extend_from_slice(b",\"other\":\"\xff\"}");
        assert!(file().resolve(&bytes).is_err());
    }
}
