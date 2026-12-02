// Copyright (c) 2024 Vladimir Krinitsyn (DBinvent.com)
use std::collections::HashMap;
use std::fmt::{Display, Formatter};
use std::hash::{DefaultHasher, Hash, Hasher};
use serde::{Deserialize, Deserializer, Serialize};
use crate::map_processor::min_map_changes;
use crate::txt::DiffOp;
use crate::vec_processor::compute_vec_diff;

// [review 2026-12-02] Deserialize by hand (below), not untagged: untagged first buffers the
// document, and a YAML number inside a map came out of that buffer as text - which the old
// NumericString then took for a number, a JSON string like "02134" included
#[derive(Clone, Serialize, Debug,  PartialEq, Eq)]
#[serde(untagged)]
pub enum GenericValue {

    // A number, which is converted to a string.
    Numeric(NumericString),

    // A regular JSON object.
    Map(HashMap<String, GenericValue>),

    // A regular JSON array.
    Array(Vec<GenericValue>),

    // A boolean value.
    Boolean(bool),

    // A string value. This should be last to avoid matching numbers.
    StringValue(String),

    // Represents a null value.
    Null,
}



// Manually implement `Hash` for MyData.
// This is necessary because `HashMap` does not implement `Hash` in Rust's standard library.
// To make it deterministic, we sort the key-value pairs before hashing.
impl Hash for GenericValue {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            GenericValue::Map(map) => {
                // Collect keys and sort them to ensure a deterministic hash.
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort_unstable();

                // Hash the number of entries and then each sorted key-value pair.
                map.len().hash(state);
                for key in keys {
                    key.hash(state);
                    map.get(key).unwrap().hash(state);
                }
            }
            GenericValue::Array(arr) => arr.hash(state),
            GenericValue::Numeric(num) => num.hash(state),
            GenericValue::Boolean(b) => b.hash(state),
            GenericValue::StringValue(s) => s.hash(state),
            GenericValue::Null => 0.hash(state), // A simple hash for a null value
        }
    }
}

pub(crate) fn hs<T: Hash>(input: &T) -> u64 {
    let mut hasher = DefaultHasher::new();
    input.hash(&mut hasher);
    
    hasher.finish()
}


#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum DocIndex {
    #[serde(rename ="n")]
    Name(String),
    #[serde(rename ="i")]
    Idx(usize)
}

#[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
/// value of changes
pub enum HunkAction {
    /// remove array element or map or document node
    /// if applied to array, then elements will shift left
    Remove,

    /// update element to a new value
    Update(GenericValue),

    /// used only for large text fields, to store text diff operations
    UpdateTxt(Vec<DiffOp>),

    /// update element of a document to a new value, same as Update for map DocIndex, but insert a new for array's DocIndex
    /// if applied to array, then elements will shift right
    Insert(GenericValue),

    /// use next Remove if need to delete the old position
    /// DocIndex must match the type of element at path
    Swap(DocIndex),

    /// Copy existing elements 
    /// DocIndex must match the type of element at path
    /// if applied to array, then elements will shift right
    Clone(DocIndex),
}

impl HunkAction {
    pub(crate) fn _is_update(&self) -> bool {
        matches!(self, HunkAction::Update(_) | HunkAction::UpdateTxt(_))
    }

}

#[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
/// chunk of changes
pub struct Hunk {
    /// path to an element to operate with
    #[serde(rename ="p")]
    pub path: Vec<DocIndex>,
    /// command to handle
    #[serde(rename ="v")]
    pub value: HunkAction,
}

impl Hunk {
    pub(crate) fn append(diff: &mut Vec<Hunk>, path: &[DocIndex], current: DocIndex, value: HunkAction) {
        let mut path = path.to_vec();
        path.push(current);
        diff.push(Self { path, value })
    }
}

impl Display for Hunk {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", serde_json::to_string(&self).unwrap_or_else(|e| format!("ERROR: {}", e)))
    }
}


impl GenericValue {
    fn as_update(&self, path: &[DocIndex]) -> Vec<Hunk> {
        vec![Hunk { path: path.to_vec(), value: HunkAction::Update(self.clone()) }]
    }

    pub(crate) fn _chars(&self) -> Vec<char> {
        match &self {
            GenericValue::StringValue(v) => v.chars().collect(),
            _ => vec![]
        }
    }

    /// identify minimum changes
    pub fn diff(base: &Self, input: &Self, path: &[DocIndex]) -> Vec<Hunk> {
        match base {
            GenericValue::Numeric(a) => {
                if let GenericValue::Numeric(b) = input {
                    if a != b {
                        input.as_update(path)
                    } else {
                        vec![]
                    }
                } else {
                    input.as_update(path)
                }
            }
            GenericValue::Map(a) => {
                if let GenericValue::Map(b) = input {
                    min_map_changes(a, b, path)
                } else {
                    input.as_update(path)
                }
            }
            GenericValue::Array(a) => {
                if let GenericValue::Array(b) = input {
                    compute_vec_diff(a, b, path)
                } else {
                    input.as_update(path)
                }
            }
            GenericValue::Boolean(a) => {
                if let GenericValue::Boolean(b) = input {
                    if a != b {
                        input.as_update(path)
                    } else {
                        vec![]
                    }
                } else {
                    input.as_update(path)
                }
            }
            GenericValue::StringValue(a) => {
                if let GenericValue::StringValue(b) = input {
                    if a != b {
                        if a.len() + b.len() > (u16::MAX >> 4) as usize {
                            // use text diff
                            let ops = crate::txt::diff(a, b);
                            vec![Hunk { path: path.to_vec(), value: HunkAction::UpdateTxt(ops) }]
                        } else {
                            input.as_update(path)
                        }
                        // input.as_update(path)
                    } else {
                        vec![]
                    }
                } else {
                    input.as_update(path)
                }
            }
            GenericValue::Null => {
                if let GenericValue::Null = input {
                    vec![]
                } else {
                    input.as_update(path)
                }
            }
        }
    }
}

// --- Parsing Functions ---
pub fn from_str_vec(s: Vec<&str>) -> GenericValue {
    GenericValue::Array(s.into_iter().map(|v| GenericValue::StringValue(v.to_string())).collect())
}

pub fn from_str_vec2(s: Vec<(&str, &str)>) -> GenericValue {
    GenericValue::Map(s.into_iter()
        .map(|(k,v)| (k.to_string(), GenericValue::StringValue(v.to_string())))
        .collect())
}

pub fn from_json(s: &str) -> Result<GenericValue, serde_json::Error> {
    serde_json::from_str(s)
}

pub fn from_yaml(s: &str) -> Result<GenericValue, serde_saphyr::Error> {
    serde_saphyr::from_str(s)
}

pub fn from_toml(s: &str) -> Result<GenericValue, toml::de::Error> {
    toml::from_str(s)
}

/// XML as this crate maps it - see xml.rs: attributes as `@name`, a repeated element
/// as an array, text beside elements as `$text`
pub fn from_xml(s: &str) -> Result<GenericValue, roxmltree::Error> {
    crate::xml::from_xml(s)
}

/// a BSON document, as DocumentDB and MongoDB store it - see bson_doc.rs: its types
/// beyond JSON's as extended JSON, `{"$oid": ...}`, `{"$date": ...}`
#[cfg(feature = "bson")]
pub fn from_bson(bytes: &[u8]) -> Result<GenericValue, bson::error::Error> {
    crate::bson_doc::from_bson(bytes)
}

/// from_bson of a document the driver has read already
#[cfg(feature = "bson")]
pub fn from_bson_document(doc: bson::Document) -> Result<GenericValue, bson::error::Error> {
    crate::bson_doc::from_bson_document(doc)
}

// --- Serialization Functions ---
pub fn to_json(value: &GenericValue) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(value)
}

pub fn to_yaml(value: &GenericValue) -> Result<String, serde_saphyr::SerializeError> {
    serde_saphyr::to_string(value)
}

pub fn to_toml(value: &GenericValue) -> Result<String, toml::ser::Error> {
    toml::to_string_pretty(value)
}

/// a map of one key, the root element - see xml.rs
pub fn to_xml(value: &GenericValue) -> Result<String, crate::DocError> {
    crate::xml::to_xml(value)
}

/// the bytes of a BSON document: a map, its keys sorted - see bson_doc.rs
#[cfg(feature = "bson")]
pub fn to_bson(value: &GenericValue) -> Result<Vec<u8>, crate::DocError> {
    crate::bson_doc::to_bson(value)
}

/// to_bson, as a document for the driver to write
#[cfg(feature = "bson")]
pub fn to_bson_document(value: &GenericValue) -> Result<bson::Document, crate::DocError> {
    crate::bson_doc::to_bson_document(value)
}

/// a string a number is read from: an integer or a float - a finite one: "NaN" and
/// "inf" are no JSON number, as a Numeric they would write as null
pub(crate) fn is_numeric(s: &str) -> bool {
    s.parse::<u128>().is_ok() || s.parse::<i128>().is_ok() || s.parse::<f64>().is_ok_and(f64::is_finite)
}




/// serde_json's name for a number it keeps as written (feature `arbitrary_precision`): a map of
/// this one key, its digits the value
const JSON_NUMBER: &str = "$serde_json::private::Number";

/// [review 2026-12-02] A value as its format typed it: a number a number, a string a string -
/// however the string reads. Each format's deserializer says which it is; nothing is guessed
impl<'de> Deserialize<'de> for GenericValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(GenericVisitor)
    }
}

struct GenericVisitor;

impl GenericVisitor {
    fn float<E>(v: f64) -> Result<GenericValue, E> {
        // a float as serde_json writes it ("1e+300", "0.1"); one that is no number is null, as
        // serde_json's Value takes it
        Ok(serde_json::Number::from_f64(v).map(|n| GenericValue::Numeric(NumericString(n.to_string()))).unwrap_or(GenericValue::Null))
    }
}

impl<'de> serde::de::Visitor<'de> for GenericVisitor {
    type Value = GenericValue;

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a document value")
    }
    fn visit_bool<E>(self, v: bool) -> Result<GenericValue, E> {
        Ok(GenericValue::Boolean(v))
    }
    fn visit_i64<E>(self, v: i64) -> Result<GenericValue, E> {
        Ok(GenericValue::Numeric(NumericString(v.to_string())))
    }
    fn visit_u64<E>(self, v: u64) -> Result<GenericValue, E> {
        Ok(GenericValue::Numeric(NumericString(v.to_string())))
    }
    fn visit_i128<E>(self, v: i128) -> Result<GenericValue, E> {
        Ok(GenericValue::Numeric(NumericString(v.to_string())))
    }
    fn visit_u128<E>(self, v: u128) -> Result<GenericValue, E> {
        Ok(GenericValue::Numeric(NumericString(v.to_string())))
    }
    fn visit_f64<E>(self, v: f64) -> Result<GenericValue, E> {
        GenericVisitor::float(v)
    }
    fn visit_str<E>(self, v: &str) -> Result<GenericValue, E> {
        Ok(GenericValue::StringValue(v.to_string()))
    }
    fn visit_string<E>(self, v: String) -> Result<GenericValue, E> {
        Ok(GenericValue::StringValue(v))
    }
    fn visit_unit<E>(self) -> Result<GenericValue, E> {
        Ok(GenericValue::Null)
    }
    fn visit_none<E>(self) -> Result<GenericValue, E> {
        Ok(GenericValue::Null)
    }
    fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<GenericValue, D::Error> {
        GenericValue::deserialize(d)
    }
    fn visit_newtype_struct<D: Deserializer<'de>>(self, d: D) -> Result<GenericValue, D::Error> {
        GenericValue::deserialize(d)
    }
    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<GenericValue, A::Error> {
        let mut v = Vec::with_capacity(seq.size_hint().unwrap_or(0).min(4096));
        while let Some(x) = seq.next_element()? {
            v.push(x);
        }
        Ok(GenericValue::Array(v))
    }
    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<GenericValue, A::Error> {
        let mut m = HashMap::with_capacity(map.size_hint().unwrap_or(0).min(4096));
        while let Some(k) = map.next_key::<String>()? {
            if k == JSON_NUMBER {
                // serde_json's number as written: its digits, the number itself
                let digits: String = map.next_value()?;
                return Ok(GenericValue::Numeric(NumericString(digits)));
            }
            let v: GenericValue = map.next_value()?;
            m.insert(k, v);
        }
        Ok(GenericValue::Map(m))
    }
}

// This is a new type that represents a string that must contain a number.
// We implement a custom `Deserialize` trait to enforce this.
#[derive(Clone, Hash, PartialEq, Eq, Debug)]
pub struct NumericString(pub String);

// Manually implement `Serialize` for NumericString.
// This is necessary to ensure that numbers are serialized as JSON numbers, not strings.
impl Serialize for NumericString {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        // Attempt to parse the inner string as a u128. This will handle large numbers.
        if let Ok(num) = self.0.parse::<u128>() {
            // If it's a number, serialize it as a number.
            serializer.serialize_u128(num)
        } else if let Ok(num) = self.0.parse::<i128>() {
            serializer.serialize_i128(num)
        } else if let Ok(num) = self.0.parse::<f64>() {
            serializer.serialize_f64(num)
        } else {
            // If it's not a valid number, serialize it as a string.
            serializer.serialize_str(&self.0)
        }
    }
}


impl<'de> Deserialize<'de> for NumericString {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        use serde_json::Value;
        // First, deserialize the incoming value as a generic `serde_json::Value`.
        // This allows us to handle both JSON numbers and strings.
        let value = Value::deserialize(deserializer)?;

        // Then, match on the type of the value to handle both cases.
        let s = match value {
            // If the value is a number, convert it to a string.
            Value::Number(num) => num.to_string(),
            // [review 2026-12-02] a string is never a number, however it reads: GenericValue is
            // untagged with Numeric first, so taking one here made "02134" the number 2134 and
            // changed a document's values no patch touched. It goes on to StringValue
            Value::String(_) => return Err(serde::de::Error::custom(tr!("generic.not_a_number"))),
            // For any other type, return an error.
            _ => {
                return Err(serde::de::Error::custom(tr!("generic.not_numeric")));
            }
        };

        Ok(NumericString(s))
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsing_test_1() {
        println!("--- JSON Example ---");
        let json_data = r#"
    {
        "name": "Rustacean",
        "age": 30,
        "is_cool": true,
        "projects": [
            "serde",
            "tokio"
        ],
        "details": {
            "version": 1.5
        }
    }"#;

        // 1. Parse the JSON data into our GenericValue.
        let mut generic_value = from_json(json_data).expect("Failed to parse JSON");
        println!("Original Parsed JSON: {:?}", generic_value);

        // 2. Modify the data using our custom structure.
        if let GenericValue::Map(ref mut map) = generic_value {
            // Update a value.
            if let Some(GenericValue::Numeric(age)) = map.get_mut("age") {
                *age = NumericString("31".to_string());
            }
            // Add a new key-value pair.
            map.insert("city".to_string(), GenericValue::StringValue("San Francisco".to_string()));
        }

        // 3. Serialize the modified data back into a JSON string.
        let modified_json = to_json(&generic_value).expect("Failed to serialize JSON");
        println!("Modified JSON:\n{}", modified_json);

        println!("\n--- YAML Example ---");
        let yaml_data = r#"
    name: "Rustacean"
    age: 30
    is_cool: true
    projects:
      - serde
      - tokio
    details:
      version: 1.6
    "#;
        let generic_yaml_value = from_yaml(yaml_data).expect("Failed to parse YAML");
        println!("Parsed YAML: {:?}", generic_yaml_value);
        let modified_yaml = to_yaml(&generic_yaml_value).expect("Failed to serialize YAML");
        println!("Serialized YAML:\n{}", modified_yaml);
        // Similarly for TOML and XML, using the respective functions.
    }


    #[test]
    fn parsing_test_2() {
        // --- Example 1: Deserializing a complex JSON object with mixed types ---
        let json_complex_data = r#"
    {
        "id": 12345678901234567890,
        "name": "Jane Doe",
        "is_active": true,
        "tags": ["alpha", "beta", "100000000000"],
        "metadata": {
            "version": 1.5,
            "nullable_field": null
        }
    }
    "#;

        let my_data_complex: GenericValue = serde_json::from_str(json_complex_data)
            .expect("Failed to deserialize complex data");
        let h = hs(&my_data_complex);
        println!("Deserialized complex data: {:?}\n hash: {h}", my_data_complex);

        println!("---");

        // --- Example 2: Deserializing a very large number (as a string) ---
        let json_numeric_string_data = r#"
    "123456789012345678901234567890"
    "#;

        let my_data_numeric_string: GenericValue = serde_json::from_str(json_numeric_string_data)
            .expect("Failed to deserialize numeric string data");

        let h = hs(&my_data_numeric_string);
        println!("Deserialized JSON numeric string: {:?}\n hash: {h}", my_data_numeric_string);
        // Expected output: Deserialized JSON numeric string: NumericId(NumericString("123456789012345678901234567890"))

        println!("---");

        // --- Example 3: Deserializing a standard string ---
        let json_string_data = r#"
    "some-string-label"
    "#;

        let my_data_string: GenericValue = serde_json::from_str(json_string_data)
            .expect("Failed to deserialize string data");
        let h = hs(&my_data_string);

        println!("Deserialized JSON string: {:?}\n hash: {h}", my_data_string);
        // Expected output: Deserialized JSON string: StringValue("some-string-label")

        println!("---");

        // --- Example 4: Deserializing a boolean ---
        let json_boolean_data = r#"
    true
    "#;

        let my_data_boolean: GenericValue = serde_json::from_str(json_boolean_data)
            .expect("Failed to deserialize boolean data");
        let h = hs(&my_data_boolean);

        println!("Deserialized JSON boolean: {:?}\n hash: {h}", my_data_boolean);
        // Expected output: Deserialized JSON boolean: Boolean(true)

        println!("---");

        // --- Example 5: Deserializing an array ---
        let json_array_data = r#"
    [
        123,
        "hello",
        false
    ]
    "#;

        let my_data_array: GenericValue = serde_json::from_str(json_array_data)
            .expect("Failed to deserialize array data");
        let h = hs(&my_data_array);

        println!("Deserialized JSON array: {:?}\n hash: {h}", my_data_array);
        // Expected output: Deserialized JSON array: Array([NumericId(NumericString("123")), StringValue("hello"), Boolean(false)])

        println!("---");

        // --- Example 6: Deserializing a null value ---
        let json_null_data = r#"
    null
    "#;

        let my_data_null: GenericValue = serde_json::from_str(json_null_data)
            .expect("Failed to deserialize null data");

        println!("Deserialized JSON null: {:?}", my_data_null);
        // Expected output: Deserialized JSON null: Null
    }

    /// The same document as JSON, YAML and TOML is the same GenericValue: numbers
    /// (a quoted one too), booleans, strings, lists and nested maps, and null where
    /// the format has one. Pinned on serde_yaml and toml 0.9, before serde-saphyr
    /// and toml 1 took their place
    #[test]
    fn json_yaml_and_toml_parse_into_the_same_values() {
        let json = r#"{"name": "Rustacean", "age": 30, "ratio": 1.5, "neg": -7, "cool": true,
            "tags": ["serde", "tokio"], "details": {"version": "1.5", "empty": "", "deep": {"ids": [1, 2]}}}"#;
        let yaml = "name: Rustacean\nage: 30\nratio: 1.5\nneg: -7\ncool: true\ntags:\n  - serde\n  - tokio\n\
            details:\n  version: '1.5'\n  empty: ''\n  deep:\n    ids: [1, 2]\n";
        let toml = "name = \"Rustacean\"\nage = 30\nratio = 1.5\nneg = -7\ncool = true\ntags = [\"serde\", \"tokio\"]\n\
            \n[details]\nversion = \"1.5\"\nempty = \"\"\n\n[details.deep]\nids = [1, 2]\n";
        let j = from_json(json).unwrap();
        assert_eq!(from_yaml(yaml).unwrap(), j, "yaml");
        assert_eq!(from_toml(toml).unwrap(), j, "toml");
        assert_eq!(from_yaml("a: ~\nb: null\n").unwrap(), from_json(r#"{"a": null, "b": null}"#).unwrap(), "yaml null");
    }

    /// What to_yaml and to_toml write, from_yaml and from_toml read back as it was
    /// (TOML has no null, so its document has none)
    #[test]
    fn yaml_and_toml_read_back_what_they_write() {
        let v = from_json(r#"{"name": "Rustacean", "age": 30, "ratio": 1.5, "neg": -7, "cool": false,
            "tags": ["serde", "tokio"], "details": {"version": "1.5", "empty": "", "deep": {"ids": [1, 2]}}}"#).unwrap();
        let y = to_yaml(&v).unwrap();
        assert_eq!(from_yaml(&y).unwrap(), v, "{}", y);
        let t = to_toml(&v).unwrap();
        assert_eq!(from_toml(&t).unwrap(), v, "{}", t);
        let n = from_json(r#"{"gone": null, "list": [null, 1]}"#).unwrap();
        let y = to_yaml(&n).unwrap();
        assert_eq!(from_yaml(&y).unwrap(), n, "{}", y);
    }

    /// [review 2026-12-02] a string that reads as a number stays a string, written back as one;
    /// a number stays a number - JSON and YAML, and through a diff and its apply
    #[test]
    fn a_numeric_string_stays_a_string() {
        let v = from_json(r#"{"zip": "02134", "e": "1e3", "v": "1.10", "n": 2134, "f": 1.5}"#).unwrap();
        let GenericValue::Map(m) = &v else { panic!("{:?}", v) };
        for k in ["zip", "e", "v"] {
            assert!(matches!(&m[k], GenericValue::StringValue(_)), "{}: {:?}", k, m[k]);
        }
        for k in ["n", "f"] {
            assert!(matches!(&m[k], GenericValue::Numeric(_)), "{}: {:?}", k, m[k]);
        }
        let back: serde_json::Value = serde_json::from_str(&to_json(&v).unwrap()).unwrap();
        assert_eq!(back["zip"], serde_json::json!("02134"));
        assert_eq!(back["v"], serde_json::json!("1.10"));
        assert_eq!(back["n"], serde_json::json!(2134));
        let y = from_yaml("zip: \"02134\"\nn: 2134\n").unwrap();
        let GenericValue::Map(m) = &y else { panic!("{:?}", y) };
        assert!(matches!(&m["zip"], GenericValue::StringValue(_)), "{:?}", m["zip"]);
        assert!(matches!(&m["n"], GenericValue::Numeric(_)), "{:?}", m["n"]);
        // a patch that changes another key leaves them as they were
        use crate::{diff::Mismatch, MismatchDoc, MismatchDocMut};
        let to = from_json(r#"{"zip": "02134", "e": "1e3", "v": "1.10", "n": 2134, "f": 2.5}"#).unwrap();
        let p = Mismatch::new(&v, &to).unwrap();
        let p: Mismatch = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        let mut got = v.clone();
        p.apply_mut(&mut got, true).unwrap();
        assert_eq!(got, to);
    }

}
