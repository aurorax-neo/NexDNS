use std::net::Ipv4Addr;
use std::str::FromStr;
use hickory_proto::op::Message;
use hickory_proto::rr::rdata::A;
use hickory_proto::rr::{Name, RData, Record, RecordType};

#[test]
fn test_rule_store_abp_and_whitelist() {
    // Test Adblock rule store
    let mut store = nexdns::pipeline::plugins::adblock::RuleStore::default();
    store.parse_rules("
        ||ads.google.com^
        ||doubleclick.net^
        @@||allowed.doubleclick.net^
        0.0.0.0 tracking.example.com
        /^bad[0-9]+\\.com/
    ");

    assert!(store.match_deny("ads.google.com").is_some());
    assert!(store.match_deny("sub.ads.google.com").is_some());
    assert!(store.match_deny("doubleclick.net").is_some());
    // Whitelist check
    assert!(store.match_deny("allowed.doubleclick.net").is_none());
    // Hosts check
    assert!(store.match_deny("tracking.example.com").is_some());
    // Regex check
    assert!(store.match_deny("bad123.com").is_some());
    assert!(store.match_deny("goodsite.com").is_none());
}

#[test]
fn test_domain_matcher() {
    let mut matcher = nexdns::pipeline::plugins::domain_match::DomainMatcher::new("test");
    matcher.load_from_text(".cn\n+.baidu.com\nqq.com");

    assert!(matcher.matches("test.cn"));
    assert!(matcher.matches("www.baidu.com"));
    assert!(matcher.matches("pan.baidu.com"));
    assert!(matcher.matches("qq.com"));
    assert!(!matcher.matches("google.com"));
}

#[test]
fn test_domain_matcher_prefixes() {
    let mut matcher = nexdns::pipeline::plugins::domain_match::DomainMatcher::new("test");
    matcher.load_from_text("domain:google.com\nfull:youtube.com\nkeyword:facebook");

    assert!(matcher.matches("google.com"));
    assert!(matcher.matches("www.google.com"));
    assert!(matcher.matches("youtube.com"));
    assert!(!matcher.matches("sub.youtube.com"));
    assert!(matcher.matches("facebook.com"));
}

#[test]
fn test_ip_matcher() {
    let mut matcher = nexdns::pipeline::plugins::ip_match::IpMatcher::new("test");
    matcher.load_from_text("192.168.0.0/16\n223.5.5.0/24");

    assert!(matcher.contains(&"192.168.1.1".parse().unwrap()));
    assert!(matcher.contains(&"223.5.5.5".parse().unwrap()));
    assert!(!matcher.contains(&"8.8.8.8".parse().unwrap()));
}

#[tokio::test]
async fn test_cache_standard_ttl() {
    let cache = nexdns::pipeline::plugins::cache::CachePlugin::new(100, false, 10, 3600);
    let name = Name::from_str("example.com.").unwrap();
    let mut msg = Message::query();
    let record = Record::from_rdata(name, 10, RData::A(A(Ipv4Addr::new(93, 184, 216, 34))));
    msg.answers.push(record);

    cache.insert("example.com", RecordType::A, msg);
    assert_eq!(cache.size(), 1);

    let res = cache.get("example.com", RecordType::A);
    assert!(res.is_some());
    let cached_msg = res.unwrap();
    assert_eq!(cached_msg.answers.len(), 1);
}

#[test]
fn test_upstream_server_parsing() {
    use nexdns::pipeline::plugins::upstream::{UpstreamServer, UpstreamProtocol};

    // Standard UDP
    let s1 = UpstreamServer::parse("mainland", "udp://223.5.5.5:53").unwrap();
    assert_eq!(s1.protocol, UpstreamProtocol::Udp);
    assert_eq!(s1.addr, "223.5.5.5:53");
    assert_eq!(s1.host_name, None);
    assert_eq!(s1.proxy, None);

    // DoH with NexDNS native URI fragment #sni=doh.360.cn
    let s2 = UpstreamServer::parse("mainland", "https://101.226.4.6/dns-query#sni=doh.360.cn").unwrap();
    assert_eq!(s2.protocol, UpstreamProtocol::Doh);
    assert_eq!(s2.addr, "https://101.226.4.6/dns-query");
    assert_eq!(s2.host_name.as_deref(), Some("doh.360.cn"));
    assert_eq!(s2.proxy, None);

    // DoH with NexDNS native URI fragment #sni=...&proxy=...
    let s3 = UpstreamServer::parse("gfw", "https://8.8.8.8/dns-query#sni=dns.google&proxy=default").unwrap();
    assert_eq!(s3.protocol, UpstreamProtocol::Doh);
    assert_eq!(s3.host_name.as_deref(), Some("dns.google"));
    assert_eq!(s3.proxy.as_deref(), Some("default"));

    // TCP with NexDNS native URI fragment #proxy=...
    let s4 = UpstreamServer::parse("overseas", "tcp://1.1.1.1:53#proxy=local_clash").unwrap();
    assert_eq!(s4.protocol, UpstreamProtocol::Tcp);
    assert_eq!(s4.proxy.as_deref(), Some("local_clash"));

    // Fallback compatibility with -host-name
    let s5 = UpstreamServer::parse("mainland", "https://101.226.4.6/dns-query -host-name doh.360.cn").unwrap();
    assert_eq!(s5.host_name.as_deref(), Some("doh.360.cn"));
}

#[test]
fn test_proxy_config_lookup() {
    use nexdns::config::{ProxyConfig, ProxyItem};

    let mut cfg = ProxyConfig::default();
    assert!(!cfg.enabled);
    assert!(cfg.socks5.is_none());
    assert!(cfg.list.is_empty());

    cfg.enabled = true;
    cfg.list = vec![
        ProxyItem {
            id: "p1".to_string(),
            name: "Node 1".to_string(),
            addr: "socks5://10.96.1.108:7890".to_string(),
            is_default: true,
        },
        ProxyItem {
            id: "p2".to_string(),
            name: "Node 2".to_string(),
            addr: "socks5://10.96.1.108:1080".to_string(),
            is_default: false,
        },
    ];

    assert_eq!(cfg.find_proxy_addr("none"), None);
    assert_eq!(cfg.find_proxy_addr("default").as_deref(), Some("socks5://10.96.1.108:7890"));
    assert_eq!(cfg.find_proxy_addr("p2").as_deref(), Some("socks5://10.96.1.108:1080"));
    assert_eq!(cfg.find_proxy_addr("socks5://127.0.0.1:9050").as_deref(), Some("socks5://127.0.0.1:9050"));

    // Disabled proxy returns None
    cfg.enabled = false;
    assert_eq!(cfg.find_proxy_addr("default"), None);
    assert_eq!(cfg.find_proxy_addr("p1"), None);
}

#[test]
fn test_cloudflare_doh_url_bypass() {
    let mut final_url = "https://cloudflare-dns.com/dns-query".to_string();
    let has_proxy = true;
    let is_cf_domain = final_url.contains("cloudflare-dns.com") || final_url.contains("dns.cloudflare.com");
    if has_proxy && is_cf_domain {
        final_url = final_url
            .replace("cloudflare-dns.com", "1.1.1.1")
            .replace("dns.cloudflare.com", "1.1.1.1");
    }
    assert_eq!(final_url, "https://1.1.1.1/dns-query");
}

#[tokio::test]
async fn test_alidns_doh() {
    use nexdns::pipeline::plugins::upstream::UpstreamServer;
    let s = UpstreamServer::parse("mainland", "https://223.5.5.5/dns-query#sni=dns.alidns.com").unwrap();
    let mut req = Message::query();
    req.add_query(hickory_proto::op::Query::query(
        Name::from_ascii("example.com.").unwrap(),
        RecordType::A,
    ));
    let bytes = req.to_vec().unwrap();
    let res = s.query(&bytes, std::time::Duration::from_millis(4000)).await;
    println!("Alidns result: {:?}", res);
    assert!(res.is_ok());
}
#[test]
fn test_reqwest_socks_scheme() {
    let p1 = reqwest::Proxy::all("socks5h://127.0.0.1:7890");
    println!("socks5h result: {:?}", p1.is_ok());
    assert!(p1.is_ok());

    let p2 = reqwest::Proxy::all("socks5://127.0.0.1:7890");
    println!("socks5 result: {:?}", p2.is_ok());
    assert!(p2.is_ok());
}

#[tokio::test]
async fn test_cache_intelligent_eviction() {
    use std::time::Duration;
    // Cache size 3, min_ttl 1, max_ttl 10
    let cache = nexdns::pipeline::plugins::cache::CachePlugin::new(3, false, 1, 10);
    let name = Name::from_str("expired.com.").unwrap();
    let mut msg_expired = Message::query();
    msg_expired.answers.push(Record::from_rdata(name, 1, RData::A(A(Ipv4Addr::new(1, 1, 1, 1)))));

    // Insert entry with 1s TTL
    cache.insert("expired.com", RecordType::A, msg_expired);

    // Insert fresh entry with 10s TTL
    let name2 = Name::from_str("fresh1.com.").unwrap();
    let mut msg_fresh1 = Message::query();
    msg_fresh1.answers.push(Record::from_rdata(name2, 10, RData::A(A(Ipv4Addr::new(2, 2, 2, 2)))));
    cache.insert("fresh1.com", RecordType::A, msg_fresh1);

    let name3 = Name::from_str("fresh2.com.").unwrap();
    let mut msg_fresh2 = Message::query();
    msg_fresh2.answers.push(Record::from_rdata(name3, 10, RData::A(A(Ipv4Addr::new(3, 3, 3, 3)))));
    cache.insert("fresh2.com", RecordType::A, msg_fresh2);

    assert_eq!(cache.size(), 3);

    // Wait 1.1s for expired.com to expire
    tokio::time::sleep(Duration::from_millis(1100)).await;

    // Insert 4th entry to trigger eviction
    let name4 = Name::from_str("fresh3.com.").unwrap();
    let mut msg_fresh3 = Message::query();
    msg_fresh3.answers.push(Record::from_rdata(name4, 10, RData::A(A(Ipv4Addr::new(4, 4, 4, 4)))));
    cache.insert("fresh3.com", RecordType::A, msg_fresh3);

    // Expired entry must be evicted, while fresh entries survive
    assert!(cache.get("expired.com", RecordType::A).is_none());
    assert!(cache.get("fresh1.com", RecordType::A).is_some());
    assert!(cache.get("fresh2.com", RecordType::A).is_some());
    assert!(cache.get("fresh3.com", RecordType::A).is_some());
}

#[test]
fn test_ip_matcher_intervals() {
    let mut matcher = nexdns::pipeline::plugins::ip_match::IpMatcher::new("test");
    matcher.load_from_text("10.0.0.0/8\n172.16.0.0/12\n192.168.0.0/16");

    assert!(matcher.contains(&"10.1.2.3".parse().unwrap()));
    assert!(matcher.contains(&"172.20.10.5".parse().unwrap()));
    assert!(matcher.contains(&"192.168.100.1".parse().unwrap()));
    assert!(!matcher.contains(&"11.0.0.1".parse().unwrap()));
    assert!(!matcher.contains(&"172.32.0.1".parse().unwrap()));
    assert!(!matcher.contains(&"192.169.0.1".parse().unwrap()));
}

#[test]
fn test_edns_cookie_echo_and_strip() {
    use hickory_proto::op::Edns;
    use hickory_proto::rr::rdata::opt::{EdnsCode, EdnsOption};

    let mut edns = Edns::new();
    let cookie_bytes = vec![1, 2, 3, 4, 5, 6, 7, 8];
    edns.options_mut().insert(EdnsOption::Unknown(10, cookie_bytes.clone()));

    let opt = edns.options().get(EdnsCode::Cookie);
    assert!(opt.is_some());

    if let Some(EdnsOption::Unknown(10, data)) = opt {
        assert_eq!(data, &cookie_bytes);
    } else {
        panic!("Expected cookie option");
    }
}

#[tokio::test]
async fn test_cname_precedes_address_records_in_speed_check() {
    use nexdns::pipeline::plugins::speed_check::SpeedCheckPlugin;
    use nexdns::pipeline::plugin::DnsPlugin;
    use nexdns::pipeline::context::QueryContext;

    let plugin = SpeedCheckPlugin::new(true, 100, 5);
    let mut resp = Message::response(1, hickory_proto::op::OpCode::Query);

    // Intentionally add A records and CNAME in mixed order
    let qname = Name::from_str("www.baidu.com.").unwrap();
    let target = Name::from_str("www.a.shifen.com.").unwrap();

    resp.answers.push(Record::from_rdata(target.clone(), 300, RData::A(A(Ipv4Addr::new(220, 181, 111, 1)))));
    resp.answers.push(Record::from_rdata(qname.clone(), 300, RData::CNAME(hickory_proto::rr::rdata::CNAME(target.clone()))));
    resp.answers.push(Record::from_rdata(target.clone(), 300, RData::A(A(Ipv4Addr::new(220, 181, 111, 2)))));

    let mut ctx = QueryContext::new("127.0.0.1".parse().unwrap(), Message::query());
    ctx.response = Some(resp);

    plugin.execute(&mut ctx).await;

    let out_resp = ctx.response.unwrap();
    assert_eq!(out_resp.answers.len(), 3);
    // First record MUST be CNAME!
    assert!(matches!(out_resp.answers[0].data, RData::CNAME(_)));
    assert_eq!(&out_resp.answers[0].name, &qname);
    // Subsequent records are A
    assert!(matches!(out_resp.answers[1].data, RData::A(_)));
    assert!(matches!(out_resp.answers[2].data, RData::A(_)));
}

#[test]
fn test_argon2_and_legacy_fallback() {
    use nexdns::db::auth::{hash_password, verify_password};
    use sha2::Digest;

    // 1. Argon2 hashing & verification
    let pass = "admin1234";
    let hash = hash_password(pass).expect("Argon2 hash should succeed");
    assert!(hash.starts_with("$argon2"));

    let (valid, should_upgrade) = verify_password(pass, &hash, "");
    assert!(valid);
    assert!(!should_upgrade);

    let (invalid, _) = verify_password("wrongpass", &hash, "");
    assert!(!invalid);

    // 2. Legacy SHA-256 fallback verification
    let salt = "test-salt-123";
    let mut hasher = sha2::Sha256::new();
    hasher.update(b"oldpassword");
    hasher.update(b":nexdns_salt:");
    hasher.update(salt.as_bytes());
    let legacy_hash = format!("{:x}", hasher.finalize());

    let (legacy_valid, upgrade_needed) = verify_password("oldpassword", &legacy_hash, salt);
    assert!(legacy_valid);
    assert!(upgrade_needed); // Must flag for automatic upgrade to Argon2!
}

#[test]
fn test_login_rate_limiting() {
    use nexdns::db::auth::AuthManager;

    let test_ip = "192.0.2.100";
    AuthManager::reset_login_attempts(test_ip);
    assert!(AuthManager::check_rate_limit(test_ip).is_ok());

    for _ in 0..4 {
        AuthManager::record_login_failure(test_ip);
        assert!(AuthManager::check_rate_limit(test_ip).is_ok());
    }

    // 5th failure triggers rate limit
    AuthManager::record_login_failure(test_ip);
    assert!(AuthManager::check_rate_limit(test_ip).is_err());

    // Reset clears the limit
    AuthManager::reset_login_attempts(test_ip);
    assert!(AuthManager::check_rate_limit(test_ip).is_ok());
}

#[tokio::test]
async fn test_dynamic_block_type_and_ttl() {
    use nexdns::pipeline::plugins::adblock::{AdblockPlugin, BlockType};
    use nexdns::pipeline::plugin::DnsPlugin;
    use nexdns::pipeline::context::QueryContext;
    use hickory_proto::op::ResponseCode;

    let plugin = AdblockPlugin::new(BlockType::ZeroIp, 45);
    plugin.load_rules_from_text("||ad.test.com^");

    // 1. ZeroIp test with custom TTL 45
    let mut req1 = Message::query();
    req1.add_query(hickory_proto::op::Query::query(
        Name::from_str("ad.test.com.").unwrap(),
        RecordType::A,
    ));
    let mut ctx1 = QueryContext::new("127.0.0.1".parse().unwrap(), req1);
    plugin.execute(&mut ctx1).await;
    let resp1 = ctx1.response.expect("Should have blocked response");
    assert_eq!(resp1.metadata.response_code, ResponseCode::NoError);
    assert_eq!(resp1.answers[0].ttl, 45);

    // 2. Dynamically change to NXDomain
    plugin.set_block_type(BlockType::NxDomain);
    let mut req2 = Message::query();
    req2.add_query(hickory_proto::op::Query::query(
        Name::from_str("ad.test.com.").unwrap(),
        RecordType::A,
    ));
    let mut ctx2 = QueryContext::new("127.0.0.1".parse().unwrap(), req2);
    plugin.execute(&mut ctx2).await;
    let resp2 = ctx2.response.expect("Should have blocked response");
    assert_eq!(resp2.metadata.response_code, ResponseCode::NXDomain);

    // 3. Dynamically change to Refused
    plugin.set_block_type(BlockType::Refused);
    let mut req3 = Message::query();
    req3.add_query(hickory_proto::op::Query::query(
        Name::from_str("ad.test.com.").unwrap(),
        RecordType::A,
    ));
    let mut ctx3 = QueryContext::new("127.0.0.1".parse().unwrap(), req3);
    plugin.execute(&mut ctx3).await;
    let resp3 = ctx3.response.expect("Should have blocked response");
    assert_eq!(resp3.metadata.response_code, ResponseCode::Refused);
}

#[tokio::test]
async fn test_cache_prefetch_trigger_under_20_percent_ttl() {
    use std::time::Duration;
    use nexdns::pipeline::plugins::cache::CachePlugin;

    let cache = CachePlugin::new(100, true, 2, 10);
    let name = Name::from_str("prefetch.example.com.").unwrap();
    let mut msg = Message::query();
    msg.answers.push(Record::from_rdata(name, 2, RData::A(A(Ipv4Addr::new(1, 2, 3, 4)))));

    cache.insert("prefetch.example.com", RecordType::A, msg);

    // Query immediately (100% TTL remaining): should NOT prefetch
    let (msg1, should_prefetch1) = cache.get_with_prefetch("prefetch.example.com", RecordType::A).unwrap();
    assert_eq!(msg1.answers.len(), 1);
    assert!(!should_prefetch1);

    // Sleep 1.65s (elapsed > 80%, remaining < 20%): MUST trigger prefetch
    tokio::time::sleep(Duration::from_millis(1650)).await;
    let (msg2, should_prefetch2) = cache.get_with_prefetch("prefetch.example.com", RecordType::A).unwrap();
    assert_eq!(msg2.answers.len(), 1);
    assert!(should_prefetch2);

    // Query immediately again: prefetched already flagged, should NOT duplicate
    let (_, should_prefetch3) = cache.get_with_prefetch("prefetch.example.com", RecordType::A).unwrap();
    assert!(!should_prefetch3);
}

#[test]
fn test_change_password_execution() {
    use nexdns::config::AuthConfig;
    use nexdns::db::auth::AuthManager;

    let mut auth_cfg = AuthConfig::default();

    // Default admin user exists
    let auth_res = AuthManager::authenticate(&mut auth_cfg, "admin", "admin1234").unwrap();
    assert!(auth_res.is_some());

    // Change password from admin1234 to newpass123
    let res = AuthManager::change_password(&mut auth_cfg, Some("admin"), "admin1234", "newpass123");
    assert!(res.is_ok(), "change_password should succeed: {:?}", res);
    assert!(auth_cfg.password.starts_with("$argon2"));

    // Verify old password no longer works
    let old_auth = AuthManager::authenticate(&mut auth_cfg, "admin", "admin1234").unwrap();
    assert!(old_auth.is_none());

    // Verify new password works
    let new_auth = AuthManager::authenticate(&mut auth_cfg, "admin", "newpass123").unwrap();
    assert!(new_auth.is_some());
}

#[test]
fn test_retention_days_migrated_and_stripped_from_yaml() {
    use nexdns::config::AppConfig;

    let yaml_with_legacy = r#"
logging:
  enabled: true
  retention_days: 1
"#;
    let mut cfg: AppConfig = serde_yaml::from_str(yaml_with_legacy).unwrap();
    cfg.normalize();
    // 1 day -> 1440 mins, and retention_days cleared
    assert_eq!(cfg.logging.retention_mins, 1440);
    assert!(cfg.logging.retention_days.is_none());

    let serialized = serde_yaml::to_string(&cfg).unwrap();
    assert!(!serialized.contains("retention_days"));
    assert!(serialized.contains("retention_mins: 1440"));
    assert!(serialized.contains("auth:"));
}

#[tokio::test]
async fn test_db_only_has_query_logs_and_cleans_up_expired_and_oversized_logs() {
    use nexdns::db::Database;

    let tmp_dir = std::env::temp_dir().join(format!("nexdns_test_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db_path = tmp_dir.join("nexdns.db");
    let db = Database::init(&db_path).unwrap();

    // Verify ONLY query_logs table exists in SQLite (excluding sqlite_ internal tables)
    {
        let conn = db.get_conn().unwrap();
        let mut stmt = conn
            .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'")
            .unwrap();
        let tables: Vec<String> = stmt
            .query_map([], |r| r.get(0))
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();
        assert_eq!(tables, vec!["query_logs".to_string()]);

        // Insert an expired log (2 hours ago) and a fresh log (now)
        let expired_ts = (chrono::Local::now() - chrono::Duration::minutes(120)).to_rfc3339();
        let fresh_ts = chrono::Local::now().to_rfc3339();
        conn.execute(
            "INSERT INTO query_logs (id, timestamp, client_ip, qname, qtype, status, rcode, duration_ms)
             VALUES ('id-1', ?1, '127.0.0.1', 'old.example.com', 'A', 'allowed', 'NoError', 1.2)",
            rusqlite::params![expired_ts],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO query_logs (id, timestamp, client_ip, qname, qtype, status, rcode, duration_ms)
             VALUES ('id-2', ?1, '127.0.0.1', 'fresh.example.com', 'A', 'allowed', 'NoError', 1.0)",
            rusqlite::params![fresh_ts],
        )
        .unwrap();
    }

    let deleted = db.cleanup_logs_older_than(60).unwrap();
    assert_eq!(deleted, 1);
    let (items, total) = db.query_logs(10, 0, None, None, None).unwrap();
    assert_eq!(total, 1);
    assert_eq!(items[0].qname, "fresh.example.com");

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn test_cache_hit_rate_only_counts_cache_path_queries() {
    use hickory_proto::op::Message;
    use nexdns::metrics::MetricsCollector;
    use nexdns::pipeline::context::{QueryContext, QueryStatus};

    let metrics = MetricsCollector::new();

    let build_ctx = |status: QueryStatus, idx: usize| {
        let mut req = Message::query();
        req.add_query(hickory_proto::op::Query::query(
            Name::from_str(&format!("host{}.example.com.", idx)).unwrap(),
            RecordType::A,
        ));
        let mut ctx = QueryContext::new("127.0.0.1".parse().unwrap(), req);
        ctx.status = status;
        ctx.finish();
        ctx
    };

    // 2 次缓存命中
    for i in 0..2 {
        metrics.record(&build_ctx(QueryStatus::Cached, i));
    }
    // 3 次回源未命中
    for i in 10..13 {
        metrics.record(&build_ctx(QueryStatus::Allowed, i));
    }
    // 5 次规则拦截 + 4 次本地重写: 均在缓存之前短路，不应进入缓存统计
    for i in 20..25 {
        metrics.record(&build_ctx(QueryStatus::Blocked, i));
    }
    for i in 30..34 {
        metrics.record(&build_ctx(QueryStatus::Rewritten, i));
    }

    let snap = metrics.snapshot();
    assert_eq!(snap.total_queries, 14);
    assert_eq!(snap.cached_queries, 2);
    // 分母只含 2 命中 + 3 回源 = 5
    assert!((snap.cache_hit_rate - 40.0).abs() < 1e-9, "hit rate was {}", snap.cache_hit_rate);

    let cache = metrics.cache_stats.snapshot();
    assert_eq!(cache.today.requests, 5);
    assert_eq!(cache.today.hits, 2);
    assert_eq!(cache.today.misses, 3);
    assert!((cache.today.hit_rate - 40.0).abs() < 1e-9);
    assert_eq!(cache.last_24h.requests, 5);
    assert_eq!(cache.last_24h.hits, 2);
    assert_eq!(cache.last_24h.misses, 3);
    assert!((cache.last_24h.hit_rate - 40.0).abs() < 1e-9);
}

#[test]
fn test_metrics_24h_scoped_reset() {
    use hickory_proto::op::Message;
    use nexdns::metrics::MetricsCollector;
    use nexdns::pipeline::context::{QueryContext, QueryStatus};

    let metrics = MetricsCollector::new();

    let record_one = |domain: &str, status: QueryStatus| {
        let mut req = Message::query();
        req.add_query(hickory_proto::op::Query::query(
            Name::from_str(&format!("{}.", domain)).unwrap(),
            RecordType::A,
        ));
        let mut ctx = QueryContext::new("10.0.0.8".parse().unwrap(), req);
        ctx.status = status;
        ctx.duration_ms = 12.0;
        metrics.record(&ctx);
    };

    record_one("good.example.com", QueryStatus::Allowed);
    record_one("good.example.com", QueryStatus::Cached);
    record_one("ad.example.com", QueryStatus::Blocked);

    let s1 = metrics.snapshot();
    assert_eq!(s1.total_queries, 3);
    assert_eq!(s1.blocked_queries, 1);
    assert_eq!(s1.cached_queries, 1);
    assert_eq!(s1.top_domains.len(), 1);
    assert_eq!(s1.top_blocked.len(), 1);
    assert_eq!(s1.top_clients.len(), 1);

    // Reset top_domains only
    metrics.reset("top_domains");
    let s2 = metrics.snapshot();
    assert!(s2.top_domains.is_empty());
    assert_eq!(s2.top_blocked.len(), 1);
    assert_eq!(s2.total_queries, 3);

    // Reset kpi_blocked only
    metrics.reset("kpi_blocked");
    let s3 = metrics.snapshot();
    assert_eq!(s3.blocked_queries, 0);
    assert_eq!(s3.block_rate, 0.0);
    assert_eq!(s3.total_queries, 3);
    assert_eq!(s3.cached_queries, 1);

    // Reset all
    metrics.reset("all");
    let s4 = metrics.snapshot();
    assert_eq!(s4.total_queries, 0);
    assert_eq!(s4.cached_queries, 0);
    assert!(s4.top_blocked.is_empty());
    assert!(s4.top_clients.is_empty());
    assert_eq!(metrics.cache_stats.snapshot().last_24h.requests, 0);
}

#[test]
fn test_udp_truncation_and_safe_mtu_limit() {
    use hickory_proto::op::{Message, MessageType, OpCode, Query};
    use hickory_proto::rr::{RData, Record};
    use nexdns::server::encode_udp_response;

    let mut resp = Message::new(0x1234, MessageType::Response, OpCode::Query);
    let qname = Name::from_str("cdn.heavy-records.example.com.").unwrap();
    resp.add_query(Query::query(qname.clone(), RecordType::A));

    for i in 0..80u8 {
        resp.add_answer(Record::from_rdata(
            qname.clone(),
            60,
            RData::A(hickory_proto::rr::rdata::A::new(10, 0, 0, i)),
        ));
    }

    // 1. 无 EDNS 客户端：限制在 512 字节以内并标记 TC=1
    let legacy_bytes = encode_udp_response(&resp, None).unwrap();
    assert!(legacy_bytes.len() <= 512, "legacy UDP size was {}", legacy_bytes.len());
    let legacy_decoded = Message::from_vec(&legacy_bytes).unwrap();
    assert!(legacy_decoded.metadata.truncation);

    // 2. 携带 EDNS 4096 的客户端：限制在 1232 字节安全 MTU 以内并标记 TC=1
    let edns_bytes = encode_udp_response(&resp, Some(4096)).unwrap();
    assert!(edns_bytes.len() <= 1232, "EDNS UDP size was {}", edns_bytes.len());
    let edns_decoded = Message::from_vec(&edns_bytes).unwrap();
    assert!(edns_decoded.metadata.truncation);
}

#[tokio::test]
async fn test_response_mode_ipv4_only_short_circuits_and_filters_cache() {
    use std::net::Ipv6Addr;
    use std::sync::Arc;
    use hickory_proto::op::{MessageType, OpCode, Query, ResponseCode};
    use hickory_proto::rr::rdata::AAAA;
    use nexdns::pipeline::context::QueryContext;
    use nexdns::pipeline::engine::PipelineEngine;
    use nexdns::pipeline::plugins::adblock::{AdblockPlugin, BlockType};
    use nexdns::pipeline::plugins::cache::CachePlugin;
    use nexdns::pipeline::plugins::domain_match::DomainListRegistry;
    use nexdns::pipeline::plugins::ip_match::IpListRegistry;
    use nexdns::pipeline::plugins::rewrite::RewritePlugin;
    use nexdns::pipeline::plugins::speed_check::SpeedCheckPlugin;
    use nexdns::pipeline::plugins::upstream::{ForwardPlugin, UpstreamGroup};

    let cache = Arc::new(CachePlugin::new(100, false, 60, 300));
    let qname = Name::from_str("dualstack.example.com.").unwrap();

    // 预置一条同时含 A 和 AAAA 的缓存响应，验证缓存命中路径同样执行 ipv4_only 过滤
    let mut cached_msg = Message::new(1, MessageType::Response, OpCode::Query);
    cached_msg.metadata.response_code = ResponseCode::NoError;
    cached_msg.add_query(Query::query(qname.clone(), RecordType::A));
    cached_msg.add_answer(Record::from_rdata(
        qname.clone(),
        60,
        RData::A(A(Ipv4Addr::new(1, 2, 3, 4))),
    ));
    cached_msg.add_answer(Record::from_rdata(
        qname.clone(),
        60,
        RData::AAAA(AAAA(Ipv6Addr::new(0x2400, 0x3200, 0, 0, 0, 0, 0, 1))),
    ));
    cache.insert("dualstack.example.com", RecordType::A, cached_msg.clone());
    cache.insert("dualstack.example.com", RecordType::AAAA, cached_msg);

    let engine = PipelineEngine::new(
        Arc::new(RewritePlugin::new()),
        Arc::new(AdblockPlugin::new(BlockType::ZeroIp, 60)),
        cache,
        Arc::new(DomainListRegistry::new()),
        Arc::new(IpListRegistry::new()),
        Arc::new(ForwardPlugin::new(Arc::new(UpstreamGroup::new("mainland", vec![], 500)))),
        Arc::new(ForwardPlugin::new(Arc::new(UpstreamGroup::new("gfw", vec![], 500)))),
        Arc::new(ForwardPlugin::new(Arc::new(UpstreamGroup::new("overseas", vec![], 500)))),
        Arc::new(SpeedCheckPlugin::new(false, 200, 5)),
        false,
        false,
        "ipv4_only".to_string(),
    );

    // 1. AAAA 查询在 ipv4_only 下前置短路为空 NoError (NODATA)，绝不返回缓存里的 AAAA
    let mut req_aaaa = Message::query();
    req_aaaa.add_query(Query::query(qname.clone(), RecordType::AAAA));
    let mut ctx_aaaa = QueryContext::new("127.0.0.1".parse().unwrap(), req_aaaa);
    engine.process(&mut ctx_aaaa).await;
    let resp_aaaa = ctx_aaaa.response.unwrap();
    assert_eq!(resp_aaaa.metadata.response_code, ResponseCode::NoError);
    assert!(resp_aaaa.answers.is_empty(), "ipv4_only 下 AAAA 查询应返回空 Answer");

    // 2. A 查询命中缓存时自动剥离混入的 AAAA 记录，只保留 A 记录
    let mut req_a = Message::query();
    req_a.add_query(Query::query(qname, RecordType::A));
    let mut ctx_a = QueryContext::new("127.0.0.1".parse().unwrap(), req_a);
    engine.process(&mut ctx_a).await;
    let resp_a = ctx_a.response.unwrap();
    assert_eq!(resp_a.answers.len(), 1);
    assert!(matches!(resp_a.answers[0].data, RData::A(_)));
}

#[tokio::test]
async fn test_proxy_and_polluted_fallback_never_query_or_cache_mainland() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::net::UdpSocket;
    use hickory_proto::op::{MessageType, OpCode, Query, ResponseCode};
    use nexdns::pipeline::context::QueryContext;
    use nexdns::pipeline::engine::PipelineEngine;
    use nexdns::pipeline::plugins::adblock::{AdblockPlugin, BlockType};
    use nexdns::pipeline::plugins::cache::CachePlugin;
    use nexdns::pipeline::plugins::domain_match::{DomainListRegistry, DomainMatcher};
    use nexdns::pipeline::plugins::ip_match::{IpListRegistry, IpMatcher};
    use nexdns::pipeline::plugins::rewrite::RewritePlugin;
    use nexdns::pipeline::plugins::speed_check::SpeedCheckPlugin;
    use nexdns::pipeline::plugins::upstream::{ForwardPlugin, UpstreamGroup, UpstreamServer};

    // 模拟大陆上游：返回典型 GFW 抢答/污染境外 IP 185.45.5.35，并统计收到的查询次数
    let mainland_hits = Arc::new(AtomicUsize::new(0));
    let mainland_hits_bg = mainland_hits.clone();
    let mock_mainland = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let mainland_addr = mock_mainland.local_addr().unwrap();
    tokio::spawn(async move {
        let mut buf = [0u8; 512];
        while let Ok((len, src)) = mock_mainland.recv_from(&mut buf).await {
            mainland_hits_bg.fetch_add(1, Ordering::SeqCst);
            if let Ok(req) = Message::from_vec(&buf[..len]) {
                let mut resp = Message::new(req.metadata.id, MessageType::Response, OpCode::Query);
                resp.metadata.response_code = ResponseCode::NoError;
                resp.queries = req.queries.clone();
                if let Some(q) = req.queries.first() {
                    resp.add_answer(Record::from_rdata(
                        q.name().clone(),
                        600,
                        RData::A(A(Ipv4Addr::new(185, 45, 5, 35))),
                    ));
                }
                let _ = mock_mainland.send_to(&resp.to_vec().unwrap(), src).await;
            }
        }
    });

    // 模拟海外无代理直连备用组 overseas：返回真实 Google IP 142.251.157.119（原始 TTL 3600s，验证 <=300s 截断）
    let mock_overseas = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let overseas_addr = mock_overseas.local_addr().unwrap();
    tokio::spawn(async move {
        let mut buf = [0u8; 512];
        while let Ok((len, src)) = mock_overseas.recv_from(&mut buf).await {
            if let Ok(req) = Message::from_vec(&buf[..len]) {
                let mut resp = Message::new(req.metadata.id, MessageType::Response, OpCode::Query);
                resp.metadata.response_code = ResponseCode::NoError;
                resp.queries = req.queries.clone();
                if let Some(q) = req.queries.first() {
                    resp.add_answer(Record::from_rdata(
                        q.name().clone(),
                        3600,
                        RData::A(A(Ipv4Addr::new(142, 251, 157, 119))),
                    ));
                }
                let _ = mock_overseas.send_to(&resp.to_vec().unwrap(), src).await;
            }
        }
    });

    let domain_reg = Arc::new(DomainListRegistry::new());
    let mut proxy_matcher = DomainMatcher::new("domain_proxy");
    proxy_matcher.load_from_text("domain:google.com");
    domain_reg.register(proxy_matcher);

    let ip_reg = Arc::new(IpListRegistry::new());
    let mut cn_ip = IpMatcher::new("ipv4_china");
    cn_ip.load_from_text("114.114.114.0/24");
    ip_reg.register(cn_ip);

    // 场景 A：代理通道瞬时故障（gfw 不可达），但海外直连加密备用组 overseas 正常
    // 预期：www.google.com 无缝切到 overseas 返回干净 IP，绝不触碰 mainland，且缓存 TTL 被截断 <= 300s
    let cache_a = Arc::new(CachePlugin::new(100, false, 60, 1800));
    let engine_a = PipelineEngine::new(
        Arc::new(RewritePlugin::new()),
        Arc::new(AdblockPlugin::new(BlockType::ZeroIp, 60)),
        cache_a.clone(),
        domain_reg.clone(),
        ip_reg.clone(),
        Arc::new(ForwardPlugin::new(Arc::new(UpstreamGroup::new(
            "mainland",
            vec![UpstreamServer::parse("mainland", &format!("udp://{}", mainland_addr)).unwrap()],
            300,
        )))),
        Arc::new(ForwardPlugin::new(Arc::new(UpstreamGroup::new(
            "gfw",
            vec![UpstreamServer::parse("gfw", "tcp://127.0.0.1:1").unwrap()],
            300,
        )))),
        Arc::new(ForwardPlugin::new(Arc::new(UpstreamGroup::new(
            "overseas",
            vec![UpstreamServer::parse("overseas", &format!("udp://{}", overseas_addr)).unwrap()],
            300,
        )))),
        Arc::new(SpeedCheckPlugin::new(false, 200, 5)),
        true,
        true,
        "dual".to_string(),
    );

    let mut req_a = Message::query();
    req_a.add_query(Query::query(Name::from_str("www.google.com.").unwrap(), RecordType::A));
    let mut ctx_a = QueryContext::new("127.0.0.1".parse().unwrap(), req_a);
    engine_a.process(&mut ctx_a).await;

    let resp_a = ctx_a.response.expect("overseas fallback should succeed");
    assert_eq!(resp_a.metadata.response_code, ResponseCode::NoError);
    assert_eq!(resp_a.answers[0].data, RData::A(A(Ipv4Addr::new(142, 251, 157, 119))));
    assert!(ctx_a.tags.contains("fallback_to_overseas"));
    assert!(!ctx_a.tags.contains("fallback_restore_mainland"));
    assert_eq!(mainland_hits.load(Ordering::SeqCst), 0, "proxy 域名绝不允许回退查询 mainland");
    let cached_msg = cache_a.get("www.google.com", RecordType::A).expect("clean overseas answer should be cached");
    assert!(cached_msg.answers[0].ttl <= 300, "境外组缓存 TTL 必须截断 <= 300s");

    // 场景 B：极端故障（gfw 与 overseas 全部中断）
    // 预期：www.google.com 直接返回不落缓存的 ServFail，严禁回退 mainland 拉取并缓存污染 IP 185.45.5.35！
    let cache_b = Arc::new(CachePlugin::new(100, false, 60, 1800));
    let engine_b = PipelineEngine::new(
        Arc::new(RewritePlugin::new()),
        Arc::new(AdblockPlugin::new(BlockType::ZeroIp, 60)),
        cache_b.clone(),
        domain_reg,
        ip_reg,
        Arc::new(ForwardPlugin::new(Arc::new(UpstreamGroup::new(
            "mainland",
            vec![UpstreamServer::parse("mainland", &format!("udp://{}", mainland_addr)).unwrap()],
            300,
        )))),
        Arc::new(ForwardPlugin::new(Arc::new(UpstreamGroup::new(
            "gfw",
            vec![UpstreamServer::parse("gfw", "tcp://127.0.0.1:1").unwrap()],
            300,
        )))),
        Arc::new(ForwardPlugin::new(Arc::new(UpstreamGroup::new(
            "overseas",
            vec![UpstreamServer::parse("overseas", "tcp://127.0.0.1:2").unwrap()],
            300,
        )))),
        Arc::new(SpeedCheckPlugin::new(false, 200, 5)),
        true,
        true,
        "dual".to_string(),
    );

    let mut req_b = Message::query();
    req_b.add_query(Query::query(Name::from_str("www.google.com.").unwrap(), RecordType::A));
    let mut ctx_b = QueryContext::new("127.0.0.1".parse().unwrap(), req_b);
    engine_b.process(&mut ctx_b).await;

    let resp_b = ctx_b.response.expect("should return ServFail");
    assert_eq!(resp_b.metadata.response_code, ResponseCode::ServFail);
    assert!(resp_b.answers.is_empty());
    assert_eq!(mainland_hits.load(Ordering::SeqCst), 0, "gfw+overseas 全挂时依然严禁回退 mainland");
    assert!(cache_b.get("www.google.com", RecordType::A).is_none(), "污染/失败结果绝不能写入缓存");

    // 场景 C：未命中规则冷门境外域名走 route:fallback，mainland 返回非中国污染 IP 185.45.5.35 且境外全断
    // 预期：识别 pollution_detected 并彻底丢弃 185.45.5.35，返回不落缓存的 ServFail，绝不恢复或缓存污染 IP！
    let mut req_c = Message::query();
    req_c.add_query(Query::query(Name::from_str("unknown-foreign.io.").unwrap(), RecordType::A));
    let mut ctx_c = QueryContext::new("127.0.0.1".parse().unwrap(), req_c);
    engine_b.process(&mut ctx_c).await;

    assert!(ctx_c.tags.contains("route:fallback"));
    assert!(ctx_c.tags.contains("pollution_detected"));
    let resp_c = ctx_c.response.expect("should return ServFail rather than polluted mainland IP");
    assert_eq!(resp_c.metadata.response_code, ResponseCode::ServFail);
    assert!(resp_c.answers.is_empty());
    assert!(cache_b.get("unknown-foreign.io", RecordType::A).is_none(), "防污染丢弃结果严禁写入缓存");
}

#[tokio::test]
async fn test_dual_stack_tcp_listener_bind_no_conflict() {
    use std::net::SocketAddr;
    use nexdns::server::bind_tcp_listener;

    let v4_addr: SocketAddr = "0.0.0.0:0".parse().unwrap();
    let v4_listener = bind_tcp_listener(v4_addr).expect("bind IPv4 TCP listener should succeed");
    let port = v4_listener.local_addr().unwrap().port();

    let v6_addr: SocketAddr = format!("[::]:{}", port).parse().unwrap();
    if let Ok(v6_listener) = bind_tcp_listener(v6_addr) {
        assert_eq!(v6_listener.local_addr().unwrap().port(), port);
    }
}

#[tokio::test]
async fn test_singleflight_coalesces_concurrent_queries_and_preserves_edns_cookies() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::net::UdpSocket;
    use hickory_proto::op::{Edns, MessageType, OpCode, Query, ResponseCode};
    use hickory_proto::rr::rdata::opt::{EdnsCode, EdnsOption};
    use nexdns::pipeline::context::QueryContext;
    use nexdns::pipeline::engine::PipelineEngine;
    use nexdns::pipeline::plugins::adblock::{AdblockPlugin, BlockType};
    use nexdns::pipeline::plugins::cache::CachePlugin;
    use nexdns::pipeline::plugins::domain_match::DomainListRegistry;
    use nexdns::pipeline::plugins::ip_match::IpListRegistry;
    use nexdns::pipeline::plugins::rewrite::RewritePlugin;
    use nexdns::pipeline::plugins::speed_check::SpeedCheckPlugin;
    use nexdns::pipeline::plugins::upstream::{ForwardPlugin, UpstreamGroup, UpstreamServer};

    let upstream_hits = Arc::new(AtomicUsize::new(0));
    let hits_clone = upstream_hits.clone();

    let mock_udp = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
    let addr = mock_udp.local_addr().unwrap();
    let mock_udp_bg = mock_udp.clone();
    tokio::spawn(async move {
        let mut buf = [0u8; 512];
        while let Ok((len, src)) = mock_udp_bg.recv_from(&mut buf).await {
            hits_clone.fetch_add(1, Ordering::SeqCst);
            let pkt = buf[..len].to_vec();
            let s_reply = mock_udp_bg.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(60)).await;
                if let Ok(req) = Message::from_vec(&pkt) {
                    let mut resp = Message::new(req.metadata.id, MessageType::Response, OpCode::Query);
                    resp.metadata.response_code = ResponseCode::NoError;
                    resp.queries = req.queries.clone();
                    if let Some(q) = req.queries.first() {
                        resp.add_answer(Record::from_rdata(
                            q.name().clone(),
                            300,
                            RData::A(A(Ipv4Addr::new(93, 184, 216, 34))),
                        ));
                    }
                    let _ = s_reply.send_to(&resp.to_vec().unwrap(), src).await;
                }
            });
        }
    });

    let srv = UpstreamServer::parse("mainland", &format!("udp://{}", addr)).unwrap();
    let engine = Arc::new(PipelineEngine::new(
        Arc::new(RewritePlugin::new()),
        Arc::new(AdblockPlugin::new(BlockType::ZeroIp, 60)),
        Arc::new(CachePlugin::new(100, false, 60, 1800)),
        Arc::new(DomainListRegistry::new()),
        Arc::new(IpListRegistry::new()),
        Arc::new(ForwardPlugin::new(Arc::new(UpstreamGroup::new("mainland", vec![srv], 1000)))),
        Arc::new(ForwardPlugin::new(Arc::new(UpstreamGroup::new("gfw", vec![], 1000)))),
        Arc::new(ForwardPlugin::new(Arc::new(UpstreamGroup::new("overseas", vec![], 1000)))),
        Arc::new(SpeedCheckPlugin::new(false, 200, 5)),
        false,
        false,
        "dual".to_string(),
    ));

    let mut handles = Vec::new();
    for i in 0..10u16 {
        let eng = engine.clone();
        handles.push(tokio::spawn(async move {
            let mut req = Message::query();
            req.metadata.id = 1000 + i;
            req.add_query(Query::query(
                Name::from_str("singleflight.example.com.").unwrap(),
                RecordType::A,
            ));
            let mut edns = Edns::new();
            let cookie = vec![i as u8; 8];
            edns.options_mut().insert(EdnsOption::Unknown(10, cookie.clone()));
            req.set_edns(edns);

            let mut ctx = QueryContext::new("127.0.0.1".parse().unwrap(), req);
            eng.process(&mut ctx).await;
            (i, cookie, ctx)
        }));
    }

    let mut coalesced_count = 0usize;
    for h in handles {
        let (i, expected_cookie, ctx) = h.await.unwrap();
        let resp = ctx.response.expect("response must be present");
        assert_eq!(resp.metadata.id, 1000 + i);
        assert_eq!(resp.metadata.response_code, ResponseCode::NoError);
        assert_eq!(resp.answers.len(), 1);
        if ctx.tags.contains("coalesced_inflight") {
            coalesced_count += 1;
        }
        let echoed = resp
            .edns
            .as_ref()
            .and_then(|e| e.options().get(EdnsCode::Cookie));
        assert_eq!(echoed, Some(&EdnsOption::Unknown(10, expected_cookie)));
    }

    assert_eq!(upstream_hits.load(Ordering::SeqCst), 1, "10 concurrent queries must coalesce into 1 upstream request");
    assert_eq!(coalesced_count, 9);
}

#[tokio::test]
async fn test_hedged_request_avoids_amplification_when_fast_and_hedges_when_slow() {
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    use tokio::net::UdpSocket;
    use hickory_proto::op::{MessageType, OpCode, Query, ResponseCode};
    use nexdns::pipeline::plugins::upstream::{UpstreamGroup, UpstreamServer};

    let spawn_mock = |delay_ms: Arc<AtomicU64>, counter: Arc<AtomicUsize>, ip: Ipv4Addr| async move {
        let sock = Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap());
        let addr = sock.local_addr().unwrap();
        let sock_bg = sock.clone();
        tokio::spawn(async move {
            let mut buf = [0u8; 512];
            while let Ok((len, src)) = sock_bg.recv_from(&mut buf).await {
                counter.fetch_add(1, Ordering::SeqCst);
                let pkt = buf[..len].to_vec();
                let d = delay_ms.load(Ordering::SeqCst);
                let s_reply = sock_bg.clone();
                tokio::spawn(async move {
                    if d > 0 {
                        tokio::time::sleep(Duration::from_millis(d)).await;
                    }
                    if let Ok(req) = Message::from_vec(&pkt) {
                        let mut resp = Message::new(req.metadata.id, MessageType::Response, OpCode::Query);
                        resp.metadata.response_code = ResponseCode::NoError;
                        resp.queries = req.queries.clone();
                        if let Some(q) = req.queries.first() {
                            resp.add_answer(Record::from_rdata(q.name().clone(), 60, RData::A(A(ip))));
                        }
                        let _ = s_reply.send_to(&resp.to_vec().unwrap(), src).await;
                    }
                });
            }
        });
        addr
    };

    let p_delay = Arc::new(AtomicU64::new(5));
    let b_delay = Arc::new(AtomicU64::new(5));
    let p_hits = Arc::new(AtomicUsize::new(0));
    let b_hits = Arc::new(AtomicUsize::new(0));

    let p_addr = spawn_mock(p_delay.clone(), p_hits.clone(), Ipv4Addr::new(1, 1, 1, 1)).await;
    let b_addr = spawn_mock(b_delay.clone(), b_hits.clone(), Ipv4Addr::new(8, 8, 8, 8)).await;

    let s_primary = UpstreamServer::parse("gfw", &format!("udp://{}", p_addr)).unwrap();
    let s_backup = UpstreamServer::parse("gfw", &format!("udp://{}", b_addr)).unwrap();
    let group = UpstreamGroup::new("gfw", vec![s_primary, s_backup], 800);

    let mut req = Message::query();
    req.add_query(Query::query(Name::from_str("fast.example.com.").unwrap(), RecordType::A));
    let req_bytes = req.to_vec().unwrap();

    // 1. Primary responds in 5ms (< hedge_delay): backup must NOT be queried!
    let res1 = group.query_parallel(&req_bytes).await.unwrap();
    assert_eq!(res1.answers.len(), 1);
    assert_eq!(p_hits.load(Ordering::SeqCst), 1);
    assert_eq!(b_hits.load(Ordering::SeqCst), 0, "Backup server should not be hit when primary is fast");

    // 2. Make primary stall for 450ms; hedge should fire backup and return backup's 8.8.8.8 quickly!
    p_delay.store(450, Ordering::SeqCst);
    let start = Instant::now();
    let res2 = group.query_parallel(&req_bytes).await.unwrap();
    let elapsed = start.elapsed();
    assert!(elapsed < Duration::from_millis(320), "Hedged request took too long: {:?}", elapsed);
    assert_eq!(b_hits.load(Ordering::SeqCst), 1, "Backup server must be hedged when primary stalls");
    assert_eq!(res2.answers[0].data, RData::A(A(Ipv4Addr::new(8, 8, 8, 8))));
}

#[tokio::test]
async fn test_prefetch_preserves_anti_pollution_and_response_mode() {
    use std::net::Ipv6Addr;
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::net::UdpSocket;
    use hickory_proto::op::{MessageType, OpCode, Query, ResponseCode};
    use hickory_proto::rr::rdata::AAAA;
    use nexdns::pipeline::context::QueryContext;
    use nexdns::pipeline::engine::PipelineEngine;
    use nexdns::pipeline::plugins::adblock::{AdblockPlugin, BlockType};
    use nexdns::pipeline::plugins::cache::CachePlugin;
    use nexdns::pipeline::plugins::domain_match::DomainListRegistry;
    use nexdns::pipeline::plugins::ip_match::{IpListRegistry, IpMatcher};
    use nexdns::pipeline::plugins::rewrite::RewritePlugin;
    use nexdns::pipeline::plugins::speed_check::SpeedCheckPlugin;
    use nexdns::pipeline::plugins::upstream::{ForwardPlugin, UpstreamGroup, UpstreamServer};

    // Mainland returns a non-China (polluted) IPv4 31.13.64.1 + IPv6
    let mainland_sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let mainland_addr = mainland_sock.local_addr().unwrap();
    tokio::spawn(async move {
        let mut buf = [0u8; 512];
        while let Ok((len, src)) = mainland_sock.recv_from(&mut buf).await {
            if let Ok(req) = Message::from_vec(&buf[..len]) {
                let mut resp = Message::new(req.metadata.id, MessageType::Response, OpCode::Query);
                resp.metadata.response_code = ResponseCode::NoError;
                resp.queries = req.queries.clone();
                if let Some(q) = req.queries.first() {
                    resp.add_answer(Record::from_rdata(q.name().clone(), 2, RData::A(A(Ipv4Addr::new(31, 13, 64, 1)))));
                    resp.add_answer(Record::from_rdata(q.name().clone(), 2, RData::AAAA(AAAA(Ipv6Addr::new(0x2a03, 0x2880, 0, 0, 0, 0, 0, 1)))));
                }
                let _ = mainland_sock.send_to(&resp.to_vec().unwrap(), src).await;
            }
        }
    });

    // GFW returns clean overseas IP 104.18.10.20 + IPv6
    let gfw_sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let gfw_addr = gfw_sock.local_addr().unwrap();
    tokio::spawn(async move {
        let mut buf = [0u8; 512];
        while let Ok((len, src)) = gfw_sock.recv_from(&mut buf).await {
            if let Ok(req) = Message::from_vec(&buf[..len]) {
                let mut resp = Message::new(req.metadata.id, MessageType::Response, OpCode::Query);
                resp.metadata.response_code = ResponseCode::NoError;
                resp.queries = req.queries.clone();
                if let Some(q) = req.queries.first() {
                    resp.add_answer(Record::from_rdata(q.name().clone(), 2, RData::A(A(Ipv4Addr::new(104, 18, 10, 20)))));
                    resp.add_answer(Record::from_rdata(q.name().clone(), 2, RData::AAAA(AAAA(Ipv6Addr::new(0x2606, 0x4700, 0, 0, 0, 0, 0, 1)))));
                }
                let _ = gfw_sock.send_to(&resp.to_vec().unwrap(), src).await;
            }
        }
    });

    let ip_reg = Arc::new(IpListRegistry::new());
    let mut cn_v4 = IpMatcher::new("ipv4_china");
    cn_v4.load_from_text("223.5.5.0/24");
    ip_reg.register(cn_v4);

    let m_srv = UpstreamServer::parse("mainland", &format!("udp://{}", mainland_addr)).unwrap();
    let g_srv = UpstreamServer::parse("gfw", &format!("udp://{}", gfw_addr)).unwrap();
    let o_srv = UpstreamServer::parse("overseas", &format!("udp://{}", gfw_addr)).unwrap();

    let engine = PipelineEngine::new(
        Arc::new(RewritePlugin::new()),
        Arc::new(AdblockPlugin::new(BlockType::ZeroIp, 60)),
        Arc::new(CachePlugin::new(100, true, 2, 10)),
        Arc::new(DomainListRegistry::new()), // Domain NOT in proxy.txt! Relies on fallback + anti_pollution!
        ip_reg,
        Arc::new(ForwardPlugin::new(Arc::new(UpstreamGroup::new("mainland", vec![m_srv], 500)))),
        Arc::new(ForwardPlugin::new(Arc::new(UpstreamGroup::new("gfw", vec![g_srv], 500)))),
        Arc::new(ForwardPlugin::new(Arc::new(UpstreamGroup::new("overseas", vec![o_srv], 500)))),
        Arc::new(SpeedCheckPlugin::new(false, 200, 5)),
        true,
        true,
        "ipv4_only".to_string(),
    );

    let make_ctx = || {
        let mut req = Message::query();
        req.add_query(Query::query(Name::from_str("uncategorized-saas.io.").unwrap(), RecordType::A));
        QueryContext::new("127.0.0.1".parse().unwrap(), req)
    };

    // 1. Cold query: hits fallback + anti_pollution -> caches clean 104.18.10.20 (with AAAA stripped)
    let mut ctx1 = make_ctx();
    engine.process(&mut ctx1).await;
    let r1 = ctx1.response.unwrap();
    assert_eq!(r1.answers.len(), 1);
    assert_eq!(r1.answers[0].data, RData::A(A(Ipv4Addr::new(104, 18, 10, 20))));

    // 2. Wait > 80% of 2s TTL to trigger background prefetch
    tokio::time::sleep(Duration::from_millis(1650)).await;
    let mut ctx2 = make_ctx();
    engine.process(&mut ctx2).await;
    assert!(ctx2.tags.contains("prefetch_triggered"));

    // 3. Give background prefetch 150ms to finish and verify cache STILL holds clean GFW IP (not polluted 31.13.64.1!)
    tokio::time::sleep(Duration::from_millis(150)).await;
    let mut ctx3 = make_ctx();
    engine.process(&mut ctx3).await;
    let r3 = ctx3.response.unwrap();
    assert_eq!(r3.answers.len(), 1, "AAAA record must remain filtered out after prefetch");
    assert_eq!(
        r3.answers[0].data,
        RData::A(A(Ipv4Addr::new(104, 18, 10, 20))),
        "Prefetch must NOT overwrite clean cache with polluted mainland IP"
    );
}

#[tokio::test]
async fn test_speed_check_bounded_cache_mode_timeout_and_shared_toggle() {
    use std::net::IpAddr;
    use std::sync::atomic::Ordering;
    use std::sync::Arc;
    use nexdns::pipeline::context::QueryContext;
    use nexdns::pipeline::engine::PipelineEngine;
    use nexdns::pipeline::plugin::DnsPlugin;
    use nexdns::pipeline::plugins::adblock::{AdblockPlugin, BlockType};
    use nexdns::pipeline::plugins::cache::CachePlugin;
    use nexdns::pipeline::plugins::domain_match::DomainListRegistry;
    use nexdns::pipeline::plugins::ip_match::IpListRegistry;
    use nexdns::pipeline::plugins::rewrite::RewritePlugin;
    use nexdns::pipeline::plugins::speed_check::SpeedCheckPlugin;
    use nexdns::pipeline::plugins::upstream::{ForwardPlugin, UpstreamGroup};

    // 1. Mode port parsing & un-truncated timeout_ms
    assert_eq!(SpeedCheckPlugin::parse_mode_ports("tcp_443"), vec![443]);
    assert_eq!(SpeedCheckPlugin::parse_mode_ports("tcp_80"), vec![80]);
    assert_eq!(SpeedCheckPlugin::parse_mode_ports("tcp_80_443"), vec![80, 443]);
    assert_eq!(SpeedCheckPlugin::parse_mode_ports("tcp:8443,443"), vec![8443, 443]);

    let sc = Arc::new(SpeedCheckPlugin::with_capacity(false, 450, 5, "tcp_443", true, "dual", 8));
    assert_eq!(sc.probe_timeout_ms(), 450);
    assert_eq!(sc.target_ports_snapshot(), vec![443]);

    // 2. Bounded cache eviction: inserting 30 distinct IPs never exceeds capacity 8
    for i in 1..=30u8 {
        sc.insert_score_for_test(IpAddr::V4(Ipv4Addr::new(10, 0, 0, i)), 20 + i as u64);
    }
    assert!(sc.cache_size() <= 8, "speed_check cache size exceeded capacity: {}", sc.cache_size());

    // 3. Shared enabled state between PipelineEngine and SpeedCheckPlugin
    let engine = PipelineEngine::new(
        Arc::new(RewritePlugin::new()),
        Arc::new(AdblockPlugin::new(BlockType::ZeroIp, 60)),
        Arc::new(CachePlugin::new(100, false, 60, 1800)),
        Arc::new(DomainListRegistry::new()),
        Arc::new(IpListRegistry::new()),
        Arc::new(ForwardPlugin::new(Arc::new(UpstreamGroup::new("mainland", vec![], 500)))),
        Arc::new(ForwardPlugin::new(Arc::new(UpstreamGroup::new("gfw", vec![], 500)))),
        Arc::new(ForwardPlugin::new(Arc::new(UpstreamGroup::new("overseas", vec![], 500)))),
        sc.clone(),
        true,
        true,
        "dual".to_string(),
    );
    assert!(!engine.speed_check_enabled.load(Ordering::SeqCst), "engine must inherit config speed_check.enabled=false");
    engine.toggle_stage("speed_check", true);
    assert!(sc.enabled.load(Ordering::SeqCst));
    assert!(engine.speed_check_enabled.load(Ordering::SeqCst));

    // 4. direct_only skips probing gfw group while preserving CNAME-first order
    let qname = Name::from_str("sub.foreign.com.").unwrap();
    let cname_target = Name::from_str("edge.foreign.com.").unwrap();
    let mut resp = Message::response(1, hickory_proto::op::OpCode::Query);
    resp.answers.push(Record::from_rdata(cname_target.clone(), 60, RData::A(A(Ipv4Addr::new(104, 16, 0, 1)))));
    resp.answers.push(Record::from_rdata(qname.clone(), 60, RData::CNAME(hickory_proto::rr::rdata::CNAME(cname_target.clone()))));
    resp.answers.push(Record::from_rdata(cname_target, 60, RData::A(A(Ipv4Addr::new(104, 16, 0, 2)))));

    let mut ctx = QueryContext::new("127.0.0.1".parse().unwrap(), Message::query());
    ctx.routing_group = Some("gfw".to_string());
    ctx.response = Some(resp);
    sc.execute(&mut ctx).await;
    assert!(ctx.tags.contains("speed_check_skipped:proxy_group"));
    let out = ctx.response.unwrap();
    assert!(matches!(out.answers[0].data, RData::CNAME(_)));
}

#[tokio::test]
async fn test_config_defaults_anti_pollution_unification_and_custom_domain_override() {
    use std::sync::Arc;
    use tokio::net::UdpSocket;
    use hickory_proto::op::{MessageType, OpCode, Query, ResponseCode};
    use nexdns::config::AppConfig;
    use nexdns::pipeline::context::QueryContext;
    use nexdns::pipeline::engine::PipelineEngine;
    use nexdns::pipeline::plugins::adblock::{AdblockPlugin, BlockType};
    use nexdns::pipeline::plugins::cache::CachePlugin;
    use nexdns::pipeline::plugins::domain_match::{DomainListRegistry, DomainMatcher};
    use nexdns::pipeline::plugins::ip_match::IpListRegistry;
    use nexdns::pipeline::plugins::rewrite::RewritePlugin;
    use nexdns::pipeline::plugins::speed_check::SpeedCheckPlugin;
    use nexdns::pipeline::plugins::upstream::{ForwardPlugin, UpstreamGroup, UpstreamServer};

    // 1. Fresh config defaults: routing.enabled=true, fallback_timeout_ms=800, upstreams.timeout_ms=4000, cache.max_ttl=1800,
    //    and overseas contains mainland-direct verified institutional & zero-SNI IP-SAN encrypted DoH resolvers
    let def_cfg = AppConfig::default();
    assert!(def_cfg.routing.enabled);
    assert!(def_cfg.routing.anti_pollution.is_none());
    assert_eq!(def_cfg.routing.fallback_timeout_ms, 800);
    assert_eq!(def_cfg.upstreams.timeout_ms, 4000);
    assert_eq!(def_cfg.cache.max_ttl, 1800);
    assert!(!def_cfg.upstreams.overseas.iter().any(|u| u.contains("1.1.1.1/dns-query#proxy=none")));
    assert!(!def_cfg.upstreams.overseas.iter().any(|u| u.contains("194.242.2.2")));
    assert!(def_cfg.upstreams.overseas.iter().any(|u| u.contains("213.202.211.221")));
    assert!(def_cfg.upstreams.overseas.iter().any(|u| u.contains("146.255.56.98")));
    assert!(def_cfg.upstreams.overseas.iter().any(|u| u.contains("158.64.1.29")));
    assert!(def_cfg.upstreams.overseas.iter().any(|u| u == "https://77.88.8.8/dns-query#proxy=none"));

    // 2. Legacy anti_pollution fields & dead overseas nodes (v0.1.9-v0.1.13) are cleanly normalized & migrated
    let legacy_yaml = r#"
anti_pollution: true
routing:
  enabled: false
  anti_pollution: true
upstreams:
  overseas:
    - "https://194.242.2.2/dns-query#sni=dns.mullvad.net&proxy=none"
    - "https://194.242.2.4/dns-query#sni=base.dns.mullvad.net&proxy=none"
    - "https://158.64.1.29/dns-query#sni=kaitain.restena.lu&proxy=none"
    - "https://185.228.169.9/doh/security-filter/#sni=doh.cleanbrowsing.org&proxy=none"
    - "https://185.95.218.43/dns-query#sni=dns.digitale-gesellschaft.ch&proxy=none"
    - "https://77.88.8.8/dns-query#sni=common.dot.dns.yandex.net&proxy=none"
"#;
    let mut parsed: AppConfig = serde_yaml::from_str(legacy_yaml).unwrap();
    parsed.normalize();
    assert!(parsed.routing.enabled, "旧版开启了 anti_pollution 时应自动升级启用统一智能分流防污染引擎");
    assert!(parsed.routing.anti_pollution.is_none());
    assert!(!parsed.upstreams.overseas.iter().any(|u| u.contains("194.242.2.2")));
    assert!(!parsed.upstreams.overseas.iter().any(|u| u.contains("185.228.169.9")));
    assert!(!parsed.upstreams.overseas.iter().any(|u| u.contains("common.dot.dns.yandex.net")));
    assert!(parsed.upstreams.overseas.iter().any(|u| u.contains("213.202.211.221")));
    assert!(parsed.upstreams.overseas.iter().any(|u| u == "https://77.88.8.8/dns-query#proxy=none"));
    assert_eq!(
        parsed.upstreams.overseas.iter().filter(|u| u.contains("158.64.1.29")).count(),
        1,
        "保留节点去重无重复"
    );
    let dumped = serde_yaml::to_string(&parsed).unwrap();
    assert!(!dumped.contains("anti_pollution"), "独立 anti_pollution 字段合并入 routing.enabled 后不再序列化");

    // 3. Longest-suffix / `full:` specificity & custom_proxy_domains override:
    //    - `domain:google.cn` in proxy.txt beats `domain:cn` in direct.txt -> route:proxy
    //    - `full:dl.l.google.com` in direct.txt beats `domain:google.com` in proxy.txt -> route:direct
    //    - `fd.myzwq.cn` in custom_proxy_domains beats `domain:cn` in direct.txt -> route:custom_proxy
    let spawn_dns = |ip: Ipv4Addr| async move {
        let sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let addr = sock.local_addr().unwrap();
        tokio::spawn(async move {
            let mut buf = [0u8; 512];
            while let Ok((len, src)) = sock.recv_from(&mut buf).await {
                if let Ok(req) = Message::from_vec(&buf[..len]) {
                    let mut resp = Message::new(req.metadata.id, MessageType::Response, OpCode::Query);
                    resp.metadata.response_code = ResponseCode::NoError;
                    resp.queries = req.queries.clone();
                    if let Some(q) = req.queries.first() {
                        resp.add_answer(Record::from_rdata(q.name().clone(), 60, RData::A(A(ip))));
                    }
                    let _ = sock.send_to(&resp.to_vec().unwrap(), src).await;
                }
            }
        });
        addr
    };

    let m_addr = spawn_dns(Ipv4Addr::new(114, 114, 114, 114)).await;
    let g_addr = spawn_dns(Ipv4Addr::new(172, 67, 1, 1)).await;

    let domain_reg = Arc::new(DomainListRegistry::new());
    let mut direct_matcher = DomainMatcher::new("domain_direct");
    direct_matcher.load_from_text("domain:cn\nfull:dl.l.google.com");
    domain_reg.register(direct_matcher);
    let mut proxy_matcher = DomainMatcher::new("domain_proxy");
    proxy_matcher.load_from_text("domain:google.cn\ndomain:google.com");
    domain_reg.register(proxy_matcher);

    let engine = PipelineEngine::new(
        Arc::new(RewritePlugin::new()),
        Arc::new(AdblockPlugin::new(BlockType::ZeroIp, 60)),
        Arc::new(CachePlugin::new(100, false, 60, 1800)),
        domain_reg,
        Arc::new(IpListRegistry::new()),
        Arc::new(ForwardPlugin::new(Arc::new(UpstreamGroup::new(
            "mainland",
            vec![UpstreamServer::parse("mainland", &format!("udp://{}", m_addr)).unwrap()],
            500,
        )))),
        Arc::new(ForwardPlugin::new(Arc::new(UpstreamGroup::new(
            "gfw",
            vec![UpstreamServer::parse("gfw", &format!("udp://{}", g_addr)).unwrap()],
            500,
        )))),
        Arc::new(ForwardPlugin::new(Arc::new(UpstreamGroup::new(
            "overseas",
            vec![UpstreamServer::parse("overseas", &format!("udp://{}", g_addr)).unwrap()],
            500,
        )))),
        Arc::new(SpeedCheckPlugin::new(false, 200, 5)),
        true,
        true,
        "dual".to_string(),
    );
    engine.update_custom_routing_domains(&[], &["fd.myzwq.cn".to_string()]);

    // 3a. custom_proxy_domains overrides domain:cn
    let mut req_cf_cn = Message::query();
    req_cf_cn.add_query(Query::query(Name::from_str("fd.myzwq.cn.").unwrap(), RecordType::A));
    let mut ctx_cf = QueryContext::new("127.0.0.1".parse().unwrap(), req_cf_cn);
    engine.process(&mut ctx_cf).await;
    assert!(ctx_cf.tags.contains("route:custom_proxy"));
    assert_eq!(ctx_cf.response.unwrap().answers[0].data, RData::A(A(Ipv4Addr::new(172, 67, 1, 1))));

    // 3b. domain:google.cn (specificity=9) beats domain:cn (specificity=2) -> route:proxy (gfw)
    for host in ["google.cn.", "www.google.cn."] {
        let mut req_gcn = Message::query();
        req_gcn.add_query(Query::query(Name::from_str(host).unwrap(), RecordType::A));
        let mut ctx_gcn = QueryContext::new("127.0.0.1".parse().unwrap(), req_gcn);
        engine.process(&mut ctx_gcn).await;
        assert!(ctx_gcn.tags.contains("route:proxy"), "{} 必须命中更具体的 domain:google.cn 走代理组", host);
        assert_eq!(ctx_gcn.response.unwrap().answers[0].data, RData::A(A(Ipv4Addr::new(172, 67, 1, 1))));
    }

    // 3c. full:dl.l.google.com (specificity=20015) beats domain:google.com (specificity=10) -> route:direct (mainland)
    let mut req_dl = Message::query();
    req_dl.add_query(Query::query(Name::from_str("dl.l.google.com.").unwrap(), RecordType::A));
    let mut ctx_dl = QueryContext::new("127.0.0.1".parse().unwrap(), req_dl);
    engine.process(&mut ctx_dl).await;
    assert!(ctx_dl.tags.contains("route:direct"));
    assert_eq!(ctx_dl.response.unwrap().answers[0].data, RData::A(A(Ipv4Addr::new(114, 114, 114, 114))));

    // 3d. ordinary .cn domain still matches domain:cn -> route:direct
    let mut req_normal_cn = Message::query();
    req_normal_cn.add_query(Query::query(Name::from_str("gov.cn.").unwrap(), RecordType::A));
    let mut ctx_cn = QueryContext::new("127.0.0.1".parse().unwrap(), req_normal_cn);
    engine.process(&mut ctx_cn).await;
    assert!(ctx_cn.tags.contains("route:direct"));
    assert_eq!(ctx_cn.response.unwrap().answers[0].data, RData::A(A(Ipv4Addr::new(114, 114, 114, 114))));
}

#[tokio::test]
async fn test_tcp_upstream_connection_pool_reuses_single_stream() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use hickory_proto::op::{MessageType, OpCode, Query, ResponseCode};
    use nexdns::pipeline::plugins::upstream::UpstreamServer;

    let accepts = Arc::new(AtomicUsize::new(0));
    let queries = Arc::new(AtomicUsize::new(0));
    let accepts_bg = accepts.clone();
    let queries_bg = queries.clone();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            accepts_bg.fetch_add(1, Ordering::SeqCst);
            let q_cnt = queries_bg.clone();
            tokio::spawn(async move {
                let mut len_buf = [0u8; 2];
                while stream.read_exact(&mut len_buf).await.is_ok() {
                    let len = u16::from_be_bytes(len_buf) as usize;
                    let mut buf = vec![0u8; len];
                    if stream.read_exact(&mut buf).await.is_err() {
                        break;
                    }
                    q_cnt.fetch_add(1, Ordering::SeqCst);
                    if let Ok(req) = Message::from_vec(&buf) {
                        let mut resp = Message::new(req.metadata.id, MessageType::Response, OpCode::Query);
                        resp.metadata.response_code = ResponseCode::NoError;
                        resp.queries = req.queries.clone();
                        if let Some(q) = req.queries.first() {
                            resp.add_answer(Record::from_rdata(q.name().clone(), 60, RData::A(A(Ipv4Addr::new(9, 9, 9, 9)))));
                        }
                        let raw = resp.to_vec().unwrap();
                        let mut framed = Vec::with_capacity(2 + raw.len());
                        framed.extend_from_slice(&(raw.len() as u16).to_be_bytes());
                        framed.extend_from_slice(&raw);
                        if stream.write_all(&framed).await.is_err() {
                            break;
                        }
                    }
                }
            });
        }
    });

    let srv = UpstreamServer::parse("mainland", &format!("tcp://{}", addr)).unwrap();
    let mut req = Message::query();
    req.add_query(Query::query(Name::from_str("reuse.example.com.").unwrap(), RecordType::A));
    let bytes = req.to_vec().unwrap();

    for _ in 0..3 {
        let resp = srv.query(&bytes, Duration::from_millis(500)).await.unwrap();
        assert_eq!(resp.answers.len(), 1);
    }

    assert_eq!(queries.load(Ordering::SeqCst), 3);
    assert_eq!(accepts.load(Ordering::SeqCst), 1, "All 3 sequential TCP DNS queries must reuse 1 pooled TCP connection");
    assert_eq!(srv.tcp_pool.idle_len(), 1);
}

#[tokio::test]
async fn test_doh_sni_with_socks5_pins_exact_ip_and_preserves_tls_sni_and_h2_alpn() {
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::sync::oneshot;
    use hickory_proto::op::Query;
    use nexdns::pipeline::plugins::upstream::{parse_doh_ip_endpoint, UpstreamServer};

    // 1. Endpoint parser handles IPv4, custom port, and IPv6
    let (sa1, path1) = parse_doh_ip_endpoint("https://8.8.8.8/dns-query").unwrap();
    assert_eq!(sa1, "8.8.8.8:443".parse().unwrap());
    assert_eq!(path1, "/dns-query");
    let (sa2, path2) = parse_doh_ip_endpoint("https://8.8.4.4:8443/resolve").unwrap();
    assert_eq!(sa2, "8.8.4.4:8443".parse().unwrap());
    assert_eq!(path2, "/resolve");
    assert!(parse_doh_ip_endpoint("https://dns.google/dns-query").is_none());

    // 2. Mock SOCKS5 server verifying:
    //    (a) `https://8.8.8.8:8443/dns-query#sni=dns.google` sends SOCKS5 ATYP=0x01 (IPv4 8.8.8.8:8443)
    //        AND TLS ClientHello carries SNI="dns.google" + ALPN="h2"!
    let proxy_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy_addr = proxy_listener.local_addr().unwrap();
    let (tx, rx) = oneshot::channel::<(u8, [u8; 4], u16, Vec<u8>)>();

    tokio::spawn(async move {
        if let Ok((mut stream, _)) = proxy_listener.accept().await {
            // Read SOCKS5 greeting (VER, NMETHODS, METHODS...)
            let mut hdr = [0u8; 2];
            stream.read_exact(&mut hdr).await.unwrap();
            let mut methods = vec![0u8; hdr[1] as usize];
            stream.read_exact(&mut methods).await.unwrap();
            // Reply NO AUTH (0x05, 0x00)
            stream.write_all(&[0x05, 0x00]).await.unwrap();

            // Read CONNECT request header: VER(5), CMD(1), RSV(0), ATYP
            let mut req_hdr = [0u8; 4];
            stream.read_exact(&mut req_hdr).await.unwrap();
            let atyp = req_hdr[3];
            let mut ip_bytes = [0u8; 4];
            if atyp == 0x01 {
                stream.read_exact(&mut ip_bytes).await.unwrap();
            } else if atyp == 0x03 {
                let mut dlen = [0u8; 1];
                stream.read_exact(&mut dlen).await.unwrap();
                let mut dom = vec![0u8; dlen[0] as usize];
                stream.read_exact(&mut dom).await.unwrap();
            }
            let mut port_buf = [0u8; 2];
            stream.read_exact(&mut port_buf).await.unwrap();
            let target_port = u16::from_be_bytes(port_buf);

            // Reply SOCKS5 tunnel established
            stream
                .write_all(&[0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0x01, 0xbb])
                .await
                .unwrap();

            // Capture TLS ClientHello bytes sent by reqwest + rustls
            let mut client_hello = vec![0u8; 1024];
            let n = stream.read(&mut client_hello).await.unwrap_or(0);
            client_hello.truncate(n);
            let _ = tx.send((atyp, ip_bytes, target_port, client_hello));
            // Close stream cleanly to end handshake immediately
        }
    });

    let mut srv = UpstreamServer::parse(
        "gfw",
        "https://8.8.8.8:8443/dns-query#sni=dns.google&proxy=default",
    )
    .unwrap();
    srv.set_proxy(Some(format!("socks5://{}", proxy_addr)));

    let mut req = Message::query();
    req.add_query(Query::query(Name::from_str("example.com.").unwrap(), RecordType::A));
    let _ = srv.query(&req.to_vec().unwrap(), Duration::from_millis(800)).await;

    let (atyp, ip_bytes, target_port, client_hello) = rx.await.expect("SOCKS5 proxy must receive connection");
    assert_eq!(atyp, 0x01, "Expected SOCKS5 ATYP=0x01 (IPv4 pinned IP), got {}", atyp);
    assert_eq!(ip_bytes, [8, 8, 8, 8]);
    assert_eq!(target_port, 8443);
    assert!(
        client_hello.windows(b"dns.google".len()).any(|w| w == b"dns.google"),
        "TLS ClientHello must carry SNI 'dns.google'"
    );
    assert!(
        client_hello.windows(3).any(|w| w == b"\x02h2"),
        "TLS ClientHello must advertise HTTP/2 ALPN 'h2'"
    );
}

#[tokio::test]
#[ignore]
async fn test_live_overseas_doh_probe() {
    use std::time::{Duration, Instant};
    use hickory_proto::op::Query;
    use nexdns::config::ProxyConfig;
    use nexdns::pipeline::plugins::upstream::UpstreamServer;

    let candidates = nexdns::config::UpstreamsConfig::default().overseas;

    let mut req1 = Message::query();
    req1.metadata.recursion_desired = true;
    req1.add_query(Query::query(Name::from_str("www.google.com.").unwrap(), RecordType::A));
    let b1 = req1.to_vec().unwrap();

    let mut req2 = Message::query();
    req2.metadata.recursion_desired = true;
    req2.add_query(Query::query(Name::from_str("x.com.").unwrap(), RecordType::A));
    let b2 = req2.to_vec().unwrap();

    let proxy_cfg = ProxyConfig::default();
    let mut handles = Vec::new();
    for raw in candidates {
        let b1c = b1.clone();
        let b2c = b2.clone();
        let pcfg = proxy_cfg.clone();
        handles.push(tokio::spawn(async move {
            let mut srv = UpstreamServer::parse("overseas", &raw).unwrap();
            srv.apply_proxy_config(&pcfg, "none");
            let t0 = Instant::now();
            let r1 = srv.query(&b1c, Duration::from_millis(4500)).await;
            let cold_ms = t0.elapsed().as_secs_f64() * 1000.0;
            let t1 = Instant::now();
            let r2 = srv.query(&b2c, Duration::from_millis(4500)).await;
            let warm_ms = t1.elapsed().as_secs_f64() * 1000.0;
            (raw, cold_ms, warm_ms, r1, r2)
        }));
    }

    for h in handles {
        let (raw, cold_ms, warm_ms, r1, r2) = h.await.unwrap();
        let m1 = r1.unwrap_or_else(|e| panic!("{} failed google.com: {}", raw, e));
        let m2 = r2.unwrap_or_else(|e| panic!("{} failed x.com: {}", raw, e));
        let g_ips: Vec<String> = m1.answers.iter().filter_map(|a| match a.data { RData::A(ip) => Some(ip.0.to_string()), _ => None }).collect();
        let x_ips: Vec<String> = m2.answers.iter().filter_map(|a| match a.data { RData::A(ip) => Some(ip.0.to_string()), _ => None }).collect();
        assert!(!g_ips.is_empty(), "{} returned empty answers for www.google.com", raw);
        assert!(!x_ips.is_empty(), "{} returned empty answers for x.com", raw);
        println!("RUSTLS PASS | warm={:5.1}ms cold={:6.1}ms | {} | google={:?} x={:?}", warm_ms, cold_ms, raw, g_ips, x_ips);
    }
}
