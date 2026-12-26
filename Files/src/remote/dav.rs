use super::*;
use quick_xml::events::Event;
use reqwest::{
    Method,
    blocking::{Body, Client},
};
const MAX_XML: u64 = 12 * 1024 * 1024;

struct Upload(File, Progress);
impl Read for Upload {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.1.check().map_err(std::io::Error::other)?;
        let len = self.0.read(buf)?;
        self.1.advance(len as u64);
        Ok(len)
    }
}
pub(super) fn call(
    site: &Site,
    sub: &str,
    op: Request<'_>,
    control: &Progress,
) -> Result<Vec<Node>> {
    let method = match &op {
        Request::List => "PROPFIND",
        Request::Create => "MKCOL",
        Request::Get(_) => "GET",
        Request::Put(_) => "PUT",
    };
    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(TIME)
        .timeout(match &op {
            Request::List | Request::Create => Duration::from_secs(24),
            _ => Duration::from_secs(900),
        })
        .build()?;
    let mut url = site.base.clone();
    if !sub.is_empty() {
        let mut path = url
            .path_segments_mut()
            .map_err(|_| anyhow::anyhow!("无效地址"))?;
        path.pop_if_empty().extend(sub.split('/'));
        if matches!(op, Request::List | Request::Create) {
            path.push("");
        }
    }
    let mut req = client.request(Method::from_bytes(method.as_bytes())?, url.clone());
    if !site.user.is_empty() {
        req = req.basic_auth(&site.user, Some(site.password.as_str()))
    }
    match &op{
        Request::List=>req=req.header("Depth","1").header("Content-Type","application/xml; charset=utf-8")
            .body(r#"<?xml version="1.0" encoding="UTF-8"?><d:propfind xmlns:d="DAV:"><d:prop><d:resourcetype/><d:getcontentlength/><d:getlastmodified/></d:prop></d:propfind>"#),
        Request::Put(p)=>{let f=File::open(p)?;let bytes=f.metadata()?.len();req=req.header("If-None-Match","*").body(Body::sized(Upload(f,control.clone()),bytes))},
        Request::Create=>req=req.header("If-None-Match","*"),
        _=>()
    }
    let res = req
        .send()
        .map_err(|e| e.without_url())
        .context("无法访问 WebDAV 服务")?;
    if !res.status().is_success() {
        bail!("WebDAV 请求失败 · HTTP {}", res.status())
    }
    match op {
        Request::List => {
            let mut bytes = Vec::new();
            res.take(MAX_XML + 1).read_to_end(&mut bytes)?;
            ensure!(bytes.len() <= MAX_XML as usize, "服务器目录响应过大");
            parse(&bytes, &url)
        }
        Request::Get(f) => {
            copy(res, f, control)?;
            Ok(vec![])
        }
        _ => Ok(vec![]),
    }
}
fn direct_child(root: &Url, href: &str) -> Option<String> {
    let resolved = root.join(href).ok()?;
    if resolved.origin() != root.origin()
        || !resolved.username().is_empty()
        || resolved.password().is_some()
    {
        return None;
    }
    let parent = decoded(root.path()).ok()?;
    let path = decoded(resolved.path()).ok()?;
    let name = path.strip_prefix(&parent)?.trim_end_matches('/');
    names::validate(name).ok()?;
    Some(name.to_string())
}
fn parse(data: &[u8], root: &Url) -> Result<Vec<Node>> {
    let mut xml = quick_xml::Reader::from_reader(data);
    let mut contents = Vec::new();
    let mut href = None;
    let mut folder = false;
    let (mut bytes, mut when) = (0, 0);
    let mut text = String::new();
    let mut multistatus = false;
    let mut depth = 0usize;
    loop {
        match xml.read_event()? {
            Event::Eof => break,
            Event::DocType(_) => bail!("不接受带外部声明的目录响应"),
            Event::Start(elem) => {
                depth += 1;
                ensure!(depth <= 48, "目录响应嵌套过深");
                text.clear();
                match elem.local_name().as_ref() {
                    "multistatus" => multistatus = true,
                    "response" => {
                        href = None;
                        folder = false;
                        bytes = 0;
                        when = 0
                    }
                    "collection" => folder = true,
                    _ => (),
                }
            }
            Event::Empty(t) if t.local_name().as_ref() == "collection" => folder = true,
            Event::Text(t) => text.push_str(&t.xml10_content()),
            Event::CData(t) => text.push_str(&t.xml10_content()),
            Event::GeneralRef(ref r) => {
                if let Some(ch) = r.resolve_char_ref()? {
                    text.push(ch)
                } else if let Some(s) = quick_xml::escape::resolve_predefined_entity(r.as_ref()) {
                    text.push_str(s)
                }
            }
            Event::End(t) => {
                depth = depth.saturating_sub(1);
                match t.local_name().as_ref() {
                    "href" => href = direct_child(root, text.trim()),
                    "getcontentlength" => bytes = text.trim().parse().unwrap_or(0),
                    "getlastmodified" => {
                        when = chrono::DateTime::parse_from_rfc2822(text.trim())
                            .map(|d| d.timestamp())
                            .unwrap_or_default()
                    }
                    "response" => {
                        if let Some(name) = href.take()
                            && let Some(e) = Node::new(name, folder, bytes, when)
                        {
                            ensure!(contents.len() < MAX_LIST, "项目过多");
                            contents.push(e)
                        }
                    }
                    _ => (),
                }
                text.clear();
            }
            _ => (),
        }
    }
    ensure!(multistatus && depth == 0, "未收到 WebDAV 目录");
    Ok(contents)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_direct_members_with_safe_local_names() {
        let root = Url::parse("https://example.invalid/files/").unwrap();
        let mut doc = String::from(r#"<d:multistatus xmlns:d="DAV:">"#);
        for name in [
            "./",
            "../b",
            "../../etc",
            "%2e%2e/z",
            "a%2fb",
            "https://other.invalid/files/x",
            "bad%5Cname",
            "CON",
            "photo%201.jpg",
            "%E7%8C%AB",
            "A&amp;B.txt",
        ] {
            doc.push_str(&format!("<d:response><d:href>{name}</d:href><d:propstat><d:prop><d:getcontentlength>23</d:getcontentlength></d:prop></d:propstat></d:response>"))
        }
        doc.push_str("</d:multistatus>");
        let names = parse(doc.as_bytes(), &root)
            .unwrap()
            .into_iter()
            .map(|n| n.name)
            .collect::<Vec<_>>();
        assert_eq!(names, ["photo 1.jpg", "猫", "A&B.txt"]);
    }
}
