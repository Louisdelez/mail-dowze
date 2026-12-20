use crate::address::Address;

/// Domaine d'une marque. `automated_only` : tout ce qui en part est envoyé par l'entreprise,
/// jamais par un employé.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrandDomain {
    pub domain: String,
    pub automated_only: bool,
}

/// Identité vérifiée par Mail Dowze, à l'origine du badge bleu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Certification {
    pub verified_on: String,
    pub method: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Brand {
    pub id: String,
    pub name: String,
    pub domains: Vec<BrandDomain>,
    pub certification: Option<Certification>,
}

/// Annuaire des entreprises : relie plusieurs domaines à une seule marque.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Directory {
    brands: Vec<Brand>,
}

impl Directory {
    pub fn new(brands: Vec<Brand>) -> Self {
        Self { brands }
    }

    /// Regroupements connus d'office. Ils n'accordent aucun badge : il faut une preuve pour cela.
    pub fn builtin() -> Self {
        Self::new(vec![Brand {
            id: "facebook".into(),
            name: "Facebook".into(),
            domains: vec![
                BrandDomain {
                    domain: "facebook.com".into(),
                    automated_only: false,
                },
                BrandDomain {
                    domain: "facebookmail.com".into(),
                    automated_only: true,
                },
            ],
            certification: None,
        }])
    }

    pub fn brand(&self, id: &str) -> Option<&Brand> {
        self.brands.iter().find(|brand| brand.id == id)
    }

    /// Marque au nom de laquelle cette adresse écrit. Seul le domaine compte :
    /// le nom affiché dans un mail peut être inventé.
    pub fn brand_for(&self, address: &Address) -> Option<&Brand> {
        let domain = address.organisation_domain();
        self.brands.iter().find(|brand| {
            brand
                .domains
                .iter()
                .any(|d| d.domain == domain && (d.automated_only || address.is_role()))
        })
    }
}
