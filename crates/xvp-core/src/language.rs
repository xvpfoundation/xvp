//! Languages as files, manifests and applications name them.

/// The three letters of ISO 639-2 and the two of ISO 639-1, for the languages that
/// films have. Some of them have two names in three letters.
const NAMES: &str = "afr af alb sq amh am ara ar arm hy asm as aze az bak ba baq eu bel be \
    ben bn bos bs bre br bul bg bur my cat ca ces cs chi zh cym cy cze cs dan da deu de \
    dut nl ell el eng en epo eo est et eus eu fao fo fas fa fin fi fra fr fre fr fry fy \
    geo ka ger de gla gd gle ga glg gl gre el guj gu hat ht hau ha heb he hin hi hrv hr \
    hun hu hye hy ibo ig ice is ind id isl is ita it jav jv jpn ja kan kn kat ka kaz kk \
    khm km kin rw kir ky kor ko kur ku lao lo lat la lav lv lit lt ltz lb mac mk mal ml \
    mao mi mar mr may ms mkd mk mlg mg mlt mt mon mn mri mi msa ms mya my nep ne nld nl \
    nno nn nob nb nor no oci oc ori or pan pa per fa pol pl por pt pus ps roh rm ron ro \
    rum ro rus ru san sa sin si slk sk slo sk slv sl sna sn snd sd som so sot st spa es \
    sqi sq srp sr sun su swa sw swe sv tam ta tat tt tel te tgk tg tgl tl tha th tib bo \
    tir ti tuk tk tur tr uig ug ukr uk urd ur uzb uz vie vi wel cy wol wo xho xh yid yi \
    yor yo zho zh zul zu";

/// The language of a tag and what follows it, such as a region. Files and many manifests use
/// three letters where BCP 47 has two, so those become two.
pub fn parts(tag: &str) -> (&str, &str) {
    let (language, rest) = tag.split_once(['-', '_']).unwrap_or((tag, ""));
    let mut names = NAMES.split_ascii_whitespace();
    while let (Some(three), Some(two)) = (names.next(), names.next()) {
        if three.eq_ignore_ascii_case(language) {
            return (two, rest);
        }
    }
    (language, rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_have_two_letters_where_there_are_some() {
        for (tag, expected) in [
            ("eng", ("en", "")),
            ("ger", ("de", "")),
            ("deu", ("de", "")),
            ("ZHO", ("zh", "")),
            ("pt-BR", ("pt", "BR")),
            ("por_BR", ("pt", "BR")),
            ("zho-Hant-TW", ("zh", "Hant-TW")),
            ("en", ("en", "")),
            ("cmn", ("cmn", "")),
            ("", ("", "")),
        ] {
            assert_eq!(parts(tag), expected);
        }
    }
}
