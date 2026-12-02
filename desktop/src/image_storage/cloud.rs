use super::{Field, ImageStorage, Options};
use crate::service::Result;
use chrono::{DateTime, Utc};
use gpui_kit::Image;
use reqwest::{Client, Url, header};
use ring::{digest, hmac};
use std::{path::Path, time::Duration};

const BUCKET: Field = Field::text("bucket", "Bucket", "");
const REGION: Field = Field::text("region", "Region", "cn-hangzhou");
const ACCESS_KEY: Field = Field::text("accessKeyId", "Access Key ID", "");
const SECRET_KEY: Field = Field::secret("secretAccessKey", "Secret Access Key");
const PUBLIC_URL: Field = Field::text(
    "publicUrl",
    "Public image base URL",
    "https://images.example.com",
);

pub(super) struct R2(Bucket);
pub(super) struct Oss(Bucket);

impl ImageStorage for R2 {
    const ID: &'static str = "r2";
    const LABEL: &'static str = "Cloudflare R2";
    const FIELDS: &'static [Field] = &[
        Field::text("accountId", "Account ID", ""),
        BUCKET,
        ACCESS_KEY,
        SECRET_KEY,
        PUBLIC_URL,
    ];

    fn help(_: &Path) -> Option<String> {
        public_url_help()
    }

    fn configure(options: &Options, _: &Path) -> Result<Self> {
        let account = required(options, "accountId", "Account ID")?;
        if account.len() != 32 || !account.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("Enter the 32-character Cloudflare Account ID.".into());
        }
        let bucket = bucket_name(options)?;
        let endpoint = format!("https://{account}.r2.cloudflarestorage.com/{bucket}/");
        Bucket::configure(options, &endpoint, "auto", Signing::S3).map(Self)
    }

    async fn save(self, name: String, image: Image) -> Result<String> {
        self.0.upload(&name, image).await
    }
}

impl ImageStorage for Oss {
    const ID: &'static str = "oss";
    const LABEL: &'static str = "Alibaba Cloud OSS";
    const FIELDS: &'static [Field] = &[REGION, BUCKET, ACCESS_KEY, SECRET_KEY, PUBLIC_URL];

    fn help(_: &Path) -> Option<String> {
        public_url_help()
    }

    fn configure(options: &Options, _: &Path) -> Result<Self> {
        let region = required(options, REGION.key, REGION.label)?;
        if !valid_dns_label(region) {
            return Err("Enter an OSS region ID, such as cn-hangzhou.".into());
        }
        let bucket = bucket_name(options)?;
        let endpoint = format!("https://{bucket}.oss-{region}.aliyuncs.com/");
        Bucket::configure(options, &endpoint, region, Signing::Oss(bucket.into())).map(Self)
    }

    async fn save(self, name: String, image: Image) -> Result<String> {
        self.0.upload(&name, image).await
    }
}

fn public_url_help() -> Option<String> {
    Some("Use the base URL where the bucket serves images, without the object path.".into())
}

enum Signing {
    S3,
    Oss(String),
}

struct Bucket {
    endpoint: Url,
    public_url: Url,
    region: String,
    access_key: String,
    secret: String,
    signing: Signing,
}

impl Bucket {
    fn configure(
        options: &Options,
        endpoint: &str,
        region: &str,
        signing: Signing,
    ) -> Result<Self> {
        let access_key = required(options, ACCESS_KEY.key, ACCESS_KEY.label)?;
        if !access_key.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
            return Err("Access Key ID must contain only letters and digits.".into());
        }
        let secret = required(options, SECRET_KEY.key, SECRET_KEY.label)?;
        let public_url = required(options, PUBLIC_URL.key, PUBLIC_URL.label)?;
        let mut public_url = Url::parse(public_url)
            .ok()
            .filter(|url| {
                url.scheme() == "https"
                    && url.host().is_some()
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.query().is_none()
                    && url.fragment().is_none()
            })
            .ok_or(
                "Enter an HTTPS public image base URL without credentials, a query, or a fragment.",
            )?;
        if !public_url.path().ends_with('/') {
            public_url
                .path_segments_mut()
                .map_err(|_| "Invalid public image base URL.")?
                .push("");
        }
        Ok(Self {
            endpoint: Url::parse(endpoint).map_err(|_| "Invalid upload endpoint.")?,
            public_url,
            region: region.into(),
            access_key: access_key.into(),
            secret: secret.into(),
            signing,
        })
    }

    async fn upload(self, name: &str, image: Image) -> Result<String> {
        let object = format!("pic/{name}");
        let url = self
            .endpoint
            .join(&object)
            .map_err(|_| "Invalid upload URL.")?;
        let reference = self
            .public_url
            .join(&object)
            .map_err(|_| "Invalid public image URL.")?;
        let content_type = image.format.mime_type();
        let signed = self.sign(&url, content_type, &image.bytes, Utc::now());
        let mut authorization = header::HeaderValue::from_str(&signed.authorization)
            .map_err(|_| "Invalid upload authorization.")?;
        authorization.set_sensitive(true);
        let http = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|_| "Couldn’t start the image upload.")?;
        let response = http
            .put(url)
            .header(header::AUTHORIZATION, authorization)
            .header(header::CONTENT_TYPE, content_type)
            .header(signed.date_header, signed.timestamp)
            .header(signed.hash_header, signed.payload_hash)
            .body(image.bytes)
            .send()
            .await
            .map_err(|error| {
                if error.is_timeout() {
                    "Image upload timed out.".to_string()
                } else {
                    format!("Couldn’t upload the image. {}", error.without_url())
                }
            })?;
        if !response.status().is_success() {
            return Err(format!(
                "Image upload failed (HTTP {}). Check the bucket and upload credentials.",
                response.status().as_u16()
            ));
        }
        Ok(reference.into())
    }

    fn sign(
        &self,
        url: &Url,
        content_type: &str,
        bytes: &[u8],
        now: DateTime<Utc>,
    ) -> SignedUpload {
        let timestamp = now.format("%Y%m%dT%H%M%SZ").to_string();
        let date = &timestamp[..8];
        let host = url.host_str().expect("configured endpoint has a host");
        let (
            algorithm,
            key_prefix,
            service,
            terminator,
            date_header,
            hash_header,
            names,
            path,
            payload_hash,
        ) = match &self.signing {
            Signing::S3 => (
                "AWS4-HMAC-SHA256",
                "AWS4",
                "s3",
                "aws4_request",
                "x-amz-date",
                "x-amz-content-sha256",
                "content-type;host;x-amz-content-sha256;x-amz-date",
                url.path().to_owned(),
                sha256(bytes),
            ),
            Signing::Oss(bucket) => (
                "OSS4-HMAC-SHA256",
                "aliyun_v4",
                "oss",
                "aliyun_v4_request",
                "x-oss-date",
                "x-oss-content-sha256",
                "host",
                format!("/{bucket}{}", url.path()),
                "UNSIGNED-PAYLOAD".into(),
            ),
        };
        let canonical_request = format!(
            "PUT\n{path}\n\ncontent-type:{content_type}\nhost:{host}\n{hash_header}:{payload_hash}\n{date_header}:{timestamp}\n\n{names}\n{payload_hash}"
        );
        let scope = format!("{date}/{}/{service}/{terminator}", self.region);
        let string_to_sign = format!(
            "{algorithm}\n{timestamp}\n{scope}\n{}",
            sha256(canonical_request.as_bytes())
        );
        let mut key = format!("{key_prefix}{}", self.secret).into_bytes();
        for part in [date, &self.region, service, terminator] {
            key = sign(&key, part).as_ref().to_vec();
        }
        let signature = hex(sign(&key, &string_to_sign).as_ref());
        let headers_field = match self.signing {
            Signing::S3 => "SignedHeaders",
            Signing::Oss(_) => "AdditionalHeaders",
        };
        let authorization = format!(
            "{algorithm} Credential={}/{scope},{headers_field}={names},Signature={signature}",
            self.access_key
        );
        SignedUpload {
            authorization,
            date_header,
            timestamp,
            hash_header,
            payload_hash,
        }
    }
}

struct SignedUpload {
    authorization: String,
    date_header: &'static str,
    timestamp: String,
    hash_header: &'static str,
    payload_hash: String,
}

fn required<'a>(options: &'a Options, key: &str, label: &str) -> Result<&'a str> {
    options
        .get(key)
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("Enter the {label} for image storage."))
}

fn bucket_name(options: &Options) -> Result<&str> {
    let name = required(options, BUCKET.key, BUCKET.label)?;
    if !valid_dns_label(name) || name.len() < 3 {
        return Err("Enter a bucket name with 3–63 lowercase letters, digits, or hyphens.".into());
    }
    Ok(name)
}

fn valid_dns_label(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 63
        && !value.starts_with('-')
        && !value.ends_with('-')
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn sign(key: &[u8], value: &str) -> hmac::Tag {
    hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), value.as_bytes())
}

fn sha256(bytes: &[u8]) -> String {
    hex(digest::digest(&digest::SHA256, bytes).as_ref())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloud_upload_signatures_cover_the_correct_bucket_path_and_headers() {
        let options = [
            ("accountId", "0123456789abcdef0123456789abcdef"),
            ("region", "cn-hangzhou"),
            ("bucket", "test-bucket"),
            ("accessKeyId", "exampleKey"),
            ("secretAccessKey", "exampleSecret"),
            ("publicUrl", "https://images.example.com/assets"),
        ]
        .into_iter()
        .map(|(key, value)| (key.into(), value.into()))
        .collect();
        let r2 = R2::configure(&options, Path::new("")).unwrap().0;
        let oss = Oss::configure(&options, Path::new("")).unwrap().0;
        let time = "2025-04-11T06:41:24Z".parse().unwrap();
        let object = "pic/image.png";
        for (bucket, endpoint, signature) in [
            (
                r2,
                "https://0123456789abcdef0123456789abcdef.r2.cloudflarestorage.com/test-bucket/pic/image.png",
                "321cd97b991cf9ba865cc5edf14a5ac370c0acde1275109db4f523825325f30f",
            ),
            (
                oss,
                "https://test-bucket.oss-cn-hangzhou.aliyuncs.com/pic/image.png",
                "669e4148166c1f770687812ed89319faa587917332b759b58b939c18011b1ff1",
            ),
        ] {
            let url = bucket.endpoint.join(object).unwrap();
            assert_eq!(url.as_str(), endpoint);
            assert_eq!(
                bucket.public_url.join(object).unwrap().as_str(),
                "https://images.example.com/assets/pic/image.png"
            );
            let signed = bucket.sign(&url, "image/png", b"image", time);
            assert_eq!(signed.authorization.rsplit_once('=').unwrap().1, signature);
        }
    }
}
