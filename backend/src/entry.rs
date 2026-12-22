use serde_json::{Map, Value, json};

const CONTAINER_CLASSES: &[&str] = &[
    "domaindns",
    "builtindomain",
    "organizationalunit",
    "container",
    "configuration",
    "site",
    "sitescontainer",
    "serverscontainer",
    "intersitetransportcontainer",
    "lostandfound",
    "msds-passwordsettingscontainer",
];

const GROUP_CLASSES: &[&str] = &[
    "group",
    "groupofnames",
    "groupofuniquenames",
    "posixgroup",
    "groupofurls",
];

fn rdns(dn: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut escaped = false;
    for (index, ch) in dn.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' => escaped = true,
            ',' => {
                parts.push(dn[start..index].trim());
                start = index + 1;
            }
            _ => {}
        }
    }
    parts.push(dn[start..].trim());
    parts
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Domain,
    OrganizationalUnit,
    Container,
    User,
    Group,
    Computer,
    Referral,
    Other,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Domain => "domain",
            Kind::OrganizationalUnit => "organizationalUnit",
            Kind::Container => "container",
            Kind::User => "user",
            Kind::Group => "group",
            Kind::Computer => "computer",
            Kind::Referral => "referral",
            Kind::Other => "other",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub dn: String,
    pub attributes: Vec<(String, Vec<String>)>,
}

impl Entry {
    pub fn new(dn: String, mut attributes: Vec<(String, Vec<String>)>) -> Self {
        attributes.sort_by_cached_key(|(name, _)| name.to_ascii_lowercase());
        Self { dn, attributes }
    }

    pub fn attr(&self, key: &str) -> Option<&str> {
        self.values(key).first().map(String::as_str)
    }

    fn is_a(&self, classes: &[&str]) -> bool {
        self.values("objectClass").iter().any(|value| {
            classes
                .iter()
                .any(|class| value.eq_ignore_ascii_case(class))
        })
    }

    pub fn values(&self, key: &str) -> &[String] {
        self.attributes
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map_or(&[][..], |(_, v)| v.as_slice())
    }

    pub fn container(&self) -> bool {
        match self.attr("hasSubordinates") {
            Some(value) if value.eq_ignore_ascii_case("TRUE") => true,
            Some(value) if value.eq_ignore_ascii_case("FALSE") => false,
            _ => self.is_a(CONTAINER_CLASSES),
        }
    }

    pub fn kind(&self) -> Kind {
        if self.is_a(&["referral"]) {
            Kind::Referral
        } else if self.is_a(&["computer"]) {
            Kind::Computer
        } else if self.is_a(GROUP_CLASSES) {
            Kind::Group
        } else if self.is_a(&["user", "person", "contact"]) {
            Kind::User
        } else if self.is_a(&["domaindns", "builtindomain"]) {
            Kind::Domain
        } else if self.is_a(&["organizationalunit"]) {
            Kind::OrganizationalUnit
        } else if self.container() {
            Kind::Container
        } else {
            Kind::Other
        }
    }

    pub fn label(&self) -> String {
        if self.dn.is_empty() {
            return "RootDSE".into();
        }
        if let Some(name) = self.attr("name").filter(|n| !n.is_empty()) {
            return name.to_owned();
        }
        let components = rdns(&self.dn);
        if components
            .iter()
            .all(|c| c.len() > 3 && c.get(..3).is_some_and(|p| p.eq_ignore_ascii_case("dc=")))
        {
            return components
                .iter()
                .map(|c| &c[3..])
                .collect::<Vec<_>>()
                .join(".");
        }
        components.first().copied().unwrap_or(&self.dn).to_owned()
    }

    pub fn to_json(&self) -> Value {
        let attributes: Map<String, Value> = self
            .attributes
            .iter()
            .map(|(name, values)| (name.clone(), json!(values)))
            .collect();
        json!({
            "dn": self.dn,
            "attributes": attributes,
            "label": self.label(),
            "kind": self.kind().as_str(),
            "isContainer": self.container(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(dn: &str, classes: &[&str], name: Option<&str>) -> Entry {
        let mut attributes = vec![(
            "objectClass".to_owned(),
            classes.iter().map(|c| c.to_string()).collect(),
        )];
        if let Some(name) = name {
            attributes.push(("name".into(), vec![name.into()]));
        }
        Entry::new(dn.into(), attributes)
    }

    #[test]
    fn computer_is_not_classified_as_user() {
        let computer = entry("CN=PC1,DC=x", &["top", "person", "user", "computer"], None);
        assert_eq!(computer.kind(), Kind::Computer);
        assert!(!computer.container());
    }

    #[test]
    fn containers_and_leaves() {
        assert_eq!(
            entry("OU=A,DC=x", &["top", "organizationalUnit"], None).kind(),
            Kind::OrganizationalUnit
        );
        assert!(entry("OU=A,DC=x", &["top", "organizationalUnit"], None).container());
        assert_eq!(
            entry("CN=Users,DC=x", &["top", "container"], None).kind(),
            Kind::Container
        );
        assert_eq!(
            entry("DC=x", &["top", "domainDNS"], None).kind(),
            Kind::Domain
        );
        let user = entry("CN=Bob,DC=x", &["top", "person", "user"], None);
        assert_eq!(user.kind(), Kind::User);
        assert!(!user.container());
        assert_eq!(
            entry("CN=G,DC=x", &["top", "group"], None).kind(),
            Kind::Group
        );
        assert_eq!(
            entry("CN=Q,DC=x", &["top", "foo"], None).kind(),
            Kind::Other
        );
    }

    #[test]
    fn has_subordinates_overrides_the_class_list() {
        let with = |classes: &[&str], value: &str| {
            Entry::new(
                "DC=example,DC=org".into(),
                vec![
                    (
                        "objectClass".into(),
                        classes.iter().map(|c| c.to_string()).collect(),
                    ),
                    ("hasSubordinates".into(), vec![value.into()]),
                ],
            )
        };
        let root = with(&["top", "dcObject", "organization"], "TRUE");
        assert!(root.container());
        assert_eq!(root.kind(), Kind::Container);
        let empty_ou = with(&["top", "organizationalUnit"], "FALSE");
        assert!(!empty_ou.container());
        assert_eq!(empty_ou.kind(), Kind::OrganizationalUnit);
        assert!(with(&["top", "organizationalUnit"], "unknown").container());
        assert!(!with(&["top", "inetOrgPerson"], "unknown").container());
    }

    #[test]
    fn standard_group_classes_are_groups() {
        for classes in [
            &["top", "groupOfNames"][..],
            &["top", "groupOfUniqueNames"],
            &["top", "posixGroup"],
            &["top", "groupOfURLs"],
            &["top", "groupOfNames", "posixGroup"],
        ] {
            let group = entry("cn=staff,ou=Groups,dc=example,dc=org", classes, None);
            assert_eq!(group.kind(), Kind::Group, "{classes:?}");
            assert!(!group.container());
        }
    }

    #[test]
    fn labels_split_only_at_unescaped_commas() {
        assert_eq!(
            entry(r"cn=Smith\, John,ou=People,dc=example,dc=org", &[], None).label(),
            r"cn=Smith\, John"
        );
        assert_eq!(
            entry(r"cn=Back\\,dc=example", &[], None).label(),
            r"cn=Back\\"
        );
        assert_eq!(
            entry(r"cn=Plus\2C Sign,dc=example", &[], None).label(),
            r"cn=Plus\2C Sign"
        );
        assert_eq!(entry("dc=example,dc=org", &[], None).label(), "example.org");
        assert_eq!(entry("cn=café,dc=example", &[], None).label(), "cn=café");
        assert_eq!(entry("é,dc=example", &[], None).label(), "é");
    }

    #[test]
    fn referrals_are_classified_before_anything_else() {
        let named = entry(
            "cn=Elsewhere,dc=example,dc=org",
            &["referral", "extensibleObject"],
            None,
        );
        assert_eq!(named.kind(), Kind::Referral);
        assert_eq!(named.to_json()["kind"], "referral");
    }

    #[test]
    fn values_returns_all_values_or_empty() {
        let e = Entry::new(
            "CN=a".into(),
            vec![("Member".into(), vec!["x".into(), "y".into()])],
        );
        assert_eq!(e.values("member"), ["x", "y"]);
        assert!(e.values("missing").is_empty());
    }

    #[test]
    fn labels() {
        assert_eq!(entry("", &[], None).label(), "RootDSE");
        assert_eq!(
            entry("CN=Bob,DC=x", &[], Some("Bob Smith")).label(),
            "Bob Smith"
        );
        assert_eq!(
            entry("DC=corp,DC=example,DC=com", &[], None).label(),
            "corp.example.com"
        );
        assert_eq!(entry("CN=Bob,OU=A,DC=x", &[], None).label(), "CN=Bob");
        assert_eq!(entry("CN=Bob,DC=x", &[], Some("")).label(), "CN=Bob");
    }

    #[test]
    fn attributes_sorted_case_insensitively_and_serialised() {
        let e = Entry::new(
            "CN=a".into(),
            vec![
                ("zeta".into(), vec!["1".into()]),
                ("Alpha".into(), vec!["2".into()]),
            ],
        );
        assert_eq!(e.attributes[0].0, "Alpha");
        let json = e.to_json();
        assert_eq!(json["kind"], "other");
        assert_eq!(json["isContainer"], false);
        assert_eq!(json["attributes"]["zeta"][0], "1");
    }
}
