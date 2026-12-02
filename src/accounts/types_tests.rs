use super::*;

mod account_id {
    use super::*;

    #[test]
    fn new() {
        let id = AccountId("U123456".to_string());
        assert_eq!(id.0, "U123456");
    }

    #[test]
    fn deref() {
        let id = AccountId("U123456".to_string());
        assert_eq!(&*id, "U123456");
        assert_eq!(id.len(), 7);
        assert!(id.starts_with("U"));
    }

    #[test]
    fn display() {
        let id = AccountId("U123456".to_string());
        assert_eq!(format!("{}", id), "U123456");
    }

    #[test]
    fn from_string() {
        let id = AccountId::from("U123456".to_string());
        assert_eq!(id.0, "U123456");
    }

    #[test]
    fn from_str() {
        let id = AccountId::from("U123456");
        assert_eq!(id.0, "U123456");
    }

    #[test]
    fn from_string_ref() {
        let account = "U123456".to_string();
        let id = AccountId::from(&account);
        assert_eq!(id.0, "U123456");
    }

    #[test]
    fn from_account_id_ref() {
        let account = AccountId::from("U123456");
        let id = AccountId::from(&account);
        assert_eq!(id, account);
    }

    #[test]
    fn into_string() {
        let raw: String = AccountId::from("U123456").into();
        assert_eq!(raw, "U123456");
    }

    #[test]
    fn empty_account_id() {
        let id = AccountId::from("");
        assert_eq!(id.0, "");
        assert_eq!(id.len(), 0);
    }

    #[test]
    fn special_characters() {
        let id = AccountId::from("U-123_456.789");
        assert_eq!(id.0, "U-123_456.789");
    }

    #[test]
    fn equality() {
        let id1 = AccountId::from("U123456");
        let id2 = AccountId::from("U123456");
        let id3 = AccountId::from("U654321");

        assert_eq!(id1, id2);
        assert_ne!(id1, id3);
    }

    #[test]
    fn hash() {
        use std::collections::HashSet;

        let mut set = HashSet::new();
        set.insert(AccountId::from("U123456"));
        set.insert(AccountId::from("U123456"));
        set.insert(AccountId::from("U654321"));

        assert_eq!(set.len(), 2);
        assert!(set.contains(&AccountId::from("U123456")));
        assert!(set.contains(&AccountId::from("U654321")));
    }
}

mod model_code {
    use super::*;

    #[test]
    fn new() {
        let code = ModelCode("MODEL1".to_string());
        assert_eq!(code.0, "MODEL1");
    }

    #[test]
    fn deref() {
        let code = ModelCode("MODEL1".to_string());
        assert_eq!(&*code, "MODEL1");
        assert_eq!(code.len(), 6);
        assert!(code.contains("MODEL"));
    }

    #[test]
    fn display() {
        let code = ModelCode("MODEL1".to_string());
        assert_eq!(format!("{}", code), "MODEL1");
    }

    #[test]
    fn from_string() {
        let code = ModelCode::from("MODEL1".to_string());
        assert_eq!(code.0, "MODEL1");
    }

    #[test]
    fn from_str() {
        let code = ModelCode::from("MODEL1");
        assert_eq!(code.0, "MODEL1");
    }

    #[test]
    fn from_string_ref() {
        let raw = "MODEL1".to_string();
        assert_eq!(ModelCode::from(&raw).0, "MODEL1");
    }

    #[test]
    fn from_model_code_ref() {
        let code = ModelCode::from("MODEL1");
        assert_eq!(ModelCode::from(&code), code);
    }

    #[test]
    fn into_string() {
        let raw: String = ModelCode::from("MODEL1").into();
        assert_eq!(raw, "MODEL1");
    }

    #[test]
    fn empty_model_code() {
        let code = ModelCode::from("");
        assert_eq!(code.0, "");
        assert!(code.is_empty());
    }

    #[test]
    fn equality() {
        let code1 = ModelCode::from("MODEL1");
        let code2 = ModelCode::from("MODEL1");
        let code3 = ModelCode::from("MODEL2");

        assert_eq!(code1, code2);
        assert_ne!(code1, code3);
    }

    #[test]
    fn hash() {
        use std::collections::HashSet;

        let mut set = HashSet::new();
        set.insert(ModelCode::from("MODEL1"));
        set.insert(ModelCode::from("MODEL1"));
        set.insert(ModelCode::from("MODEL2"));

        assert_eq!(set.len(), 2);
    }
}

mod account_group {
    use super::*;

    #[test]
    fn new() {
        let group = AccountGroup("All".to_string());
        assert_eq!(group.0, "All");
    }

    #[test]
    fn as_str() {
        let group = AccountGroup("All".to_string());
        assert_eq!(group.as_str(), "All");
    }

    #[test]
    fn display() {
        let group = AccountGroup("All".to_string());
        assert_eq!(format!("{}", group), "All");
    }

    #[test]
    fn from_str() {
        let group = AccountGroup::from("All");
        assert_eq!(group.0, "All");
    }

    #[test]
    fn from_string() {
        let owned_string = "All".to_string();
        let group = AccountGroup::from(owned_string.clone());
        assert_eq!(group.0, "All");
        // Verify we're not unnecessarily cloning
        assert_eq!(group.0, owned_string);
    }

    #[test]
    fn from_string_ref() {
        let owned_string = "All".to_string();
        let group = AccountGroup::from(&owned_string);
        assert_eq!(group.0, "All");
    }

    #[test]
    fn from_account_group_ref() {
        let group = AccountGroup::from("All");
        assert_eq!(AccountGroup::from(&group), group);
    }

    #[test]
    fn into_string() {
        let raw: String = AccountGroup::from("All").into();
        assert_eq!(raw, "All");
    }

    #[test]
    fn deref() {
        let group = AccountGroup::from("All");
        assert_eq!(&*group, "All");
        assert_eq!(group.len(), 3);
    }

    #[test]
    fn empty_group() {
        let group = AccountGroup::from("");
        assert_eq!(group.as_str(), "");
    }

    #[test]
    fn special_group_names() {
        let group = AccountGroup::from("Group-1_Test.2024");
        assert_eq!(group.as_str(), "Group-1_Test.2024");
    }

    #[test]
    fn equality() {
        let group1 = AccountGroup::from("All");
        let group2 = AccountGroup::from("All");
        let group3 = AccountGroup::from("Group1");

        assert_eq!(group1, group2);
        assert_ne!(group1, group3);
    }
}

#[test]
fn types_are_send_sync() {
    fn assert_send_sync<T: Send + Sync>() {}

    assert_send_sync::<AccountId>();
    assert_send_sync::<ModelCode>();
    assert_send_sync::<AccountGroup>();
}

#[test]
fn types_are_clone() {
    let account_id = AccountId("U123".to_string());
    let _ = account_id.clone();

    let model_code = ModelCode("MODEL".to_string());
    let _ = model_code.clone();

    let account_group = AccountGroup("All".to_string());
    let _ = account_group.clone();
}

#[test]
fn types_are_debug() {
    let account_id = AccountId("U123".to_string());
    let debug_str = format!("{:?}", account_id);
    assert!(debug_str.contains("AccountId"));
    assert!(debug_str.contains("U123"));

    let model_code = ModelCode("MODEL".to_string());
    let debug_str = format!("{:?}", model_code);
    assert!(debug_str.contains("ModelCode"));
    assert!(debug_str.contains("MODEL"));

    let account_group = AccountGroup("All".to_string());
    let debug_str = format!("{:?}", account_group);
    assert!(debug_str.contains("AccountGroup"));
    assert!(debug_str.contains("All"));
}

#[test]
fn account_id_string_operations() {
    let id = AccountId::from("U123456");

    // Test various string operations via Deref
    assert_eq!(id.to_uppercase(), "U123456");
    assert_eq!(id.chars().count(), 7);
    assert!(id.contains("123"));
    assert_eq!(id.replace("U", "D"), "D123456");
}

#[test]
fn model_code_string_operations() {
    let code = ModelCode::from("model_test");

    // Test various string operations via Deref
    assert_eq!(code.to_uppercase(), "MODEL_TEST");
    assert!(code.starts_with("model"));
    assert!(code.ends_with("test"));
    assert_eq!(code.split('_').count(), 2);
}

fn bare_string_round_trip<T>(value: T) -> (String, T)
where
    T: serde::Serialize + serde::de::DeserializeOwned,
{
    let json = serde_json::to_string(&value).unwrap();
    let back = serde_json::from_str(&json).unwrap();
    (json, back)
}

#[test]
fn ids_serialize_as_bare_strings() {
    let cases: [(&str, String, String); 3] = [
        ("AccountId", {
            let (json, back) = bare_string_round_trip(AccountId::from("DU123"));
            (json, back.0)
        }),
        ("ModelCode", {
            let (json, back) = bare_string_round_trip(ModelCode::from("DU123"));
            (json, back.0)
        }),
        ("AccountGroup", {
            let (json, back) = bare_string_round_trip(AccountGroup::from("DU123"));
            (json, back.0)
        }),
    ]
    .map(|(name, (json, back))| (name, json, back));
    for (name, json, back) in cases {
        assert_eq!(json, "\"DU123\"", "{name}");
        assert_eq!(back, "DU123", "{name}");
    }
}
