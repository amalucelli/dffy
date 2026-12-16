use super::super::Kind;
use super::super::tests::{all, in_all};

/// What the new file at `path` can do, each as `kind name`, or as the line
/// it's on where it has none.
fn powers(path: &str, text: &str) -> Vec<String> {
    told(&[(path, "", text)])
}

fn told(files: &[(&str, &str, &str)]) -> Vec<String> {
    let all = all(files);
    // What a Go file exports pins a contract, whatever it can do.
    let all = all
        .iter()
        .filter(|fact| fact.kind != Kind::ContractExported);
    let places = all.flat_map(|fact| fact.places.iter().map(move |seen| (fact.kind, seen)));
    places
        .map(|(kind, seen)| format!("{kind:?} {}", seen.about.as_deref().unwrap_or(&seen.text)))
        .collect()
}

/// Checks that each new file says what it's listed with, and nothing as a
/// test, or a Rust one as Cargo's example.
fn check(rows: &[(&str, &str, &[&str])]) {
    for (path, text, want) in rows {
        assert_eq!(powers(path, text), *want, "{path}\n{text}");
        let name = path.rsplit('/').next().unwrap_or_default();
        let rust = std::path::Path::new(name)
            .extension()
            .is_some_and(|of| of == "rs");
        for folder in ["tests", "examples"]
            .iter()
            .filter(|of| rust || **of != "examples")
        {
            let aside = powers(&format!("{folder}/{name}"), text);
            assert_eq!(aside, [""; 0], "{folder}/{name}\n{text}");
        }
    }
}

#[test]
fn a_host_that_is_talked_to_is_seen() {
    check(&[
        (
            "src/a.go",
            "package a\n\nconst apiURL = \"https://api.acme.io/v1\"\n\nfunc b() {\n\thttp.Get(\"http://one.acme.io:80/x?y\")\n\tc := Client{BaseURL: \"https://two.acme.io\"}\n}\n",
            &["Host api.acme.io", "Host one.acme.io", "Host two.acme.io"],
        ),
        (
            "src/a.ts",
            "const a = await fetch(`https://api.acme.io/${b}`);\nconst c = new Client({ baseURL: d ?? 'https://two.acme.io' });\nexport class E { endpoint = 'wss://three.acme.io/'; url = 'https://api.four.io'; }\nfetch('https://api.acme.io/again');\n",
            &[
                "Host api.acme.io",
                "Host two.acme.io",
                "Host three.acme.io",
                "Host api.four.io",
            ],
        ),
        (
            "src/a.py",
            "API_URL = \"https://api.acme.io\"\nrequests.post(f\"https://two.acme.io/{a}\", json=b)\ndef c(base_url: str = \"https://three.acme.io\"):\n    pass\n",
            &["Host api.acme.io", "Host two.acme.io", "Host three.acme.io"],
        ),
        (
            "src/a.rs",
            "const API_URL: &str = \"https://api.acme.io\";\nfn a() {\n    client.get(\"https://two.acme.io/x\");\n}\n",
            &["Host api.acme.io", "Host two.acme.io"],
        ),
    ]);
}

/// It's shown, named or explained, and not talked to.
#[test]
fn a_host_that_is_only_mentioned_is_not_seen() {
    for (path, text) in [
        (
            "src/a.ts",
            "// const apiUrl = 'https://a.acme.io';\nconst docsUrl = 'https://b.acme.io';\nconst a = { documentationUrl: 'https://c.acme.io', xmlns: 'http://d.acme.io' };\nthrow new Error('See https://e.acme.io');\nlog('https://f.acme.io');\nfetch('http://localhost:80');\nfetch('https://example.com/x');\nfetch('https://api.example.org/x');\nfetch(`https://${g}.acme.io`);\nconst apiUrl = 'https://docs.acme.io/h';\nconst profileUrl = `https://k.acme.io/${l}`;\nconst url = 'https://m.acme.io/n';\nconst url = 'https://github.com/acme/i/issues/1';\nif (url === 'https://j.acme.io') {\n}\n",
        ),
        (
            "src/a.go",
            "package a\n\nconst url = \"http://www.w3.org/2000/svg\"\n\nvar x = Command{Example: \"https://a.acme.io\", Long: \"See https://b.acme.io\"}\n\nfunc b() {\n\tfmt.Fprintln(w, \"https://c.acme.io\")\n}\n",
        ),
        (
            "src/a.rs",
            "/// Asks `https://a.acme.io`.\nconst HELP_URL: &str = \"https://b.acme.io\";\n",
        ),
    ] {
        assert_eq!(powers(path, text), [""; 0], "{path}");
    }
}

#[test]
fn a_setting_that_is_read_is_seen() {
    check(&[
        (
            "src/a.go",
            "package a\n\nfunc b() {\n\tc := os.Getenv(\"C_D\")\n\te, ok := os.LookupEnv(\"E_F\")\n\tos.Getenv(g)\n\tos.Setenv(\"H_I\", j)\n}\n\ntype K struct {\n\tL string `json:\"l\" env:\"L_M,required\"`\n}\n",
            &["Setting C_D", "Setting E_F", "Setting L_M"],
        ),
        (
            "src/a.ts",
            "const a = process.env.A_B ?? import.meta.env.VITE_C;\nconst d = process.env['D_E'];\nconst { F_G, H_I: j } = process.env;\nconst k = Deno.env.get('K_L');\nprocess.env.M_N = 'o';\nif (process.env.NODE_ENV === 'x' || import.meta.env.DEV) {\n}\nconst p = process.env[q];\nconst r = { ...process.env };\n",
            &[
                "Setting A_B",
                "Setting VITE_C",
                "Setting D_E",
                "Setting F_G",
                "Setting H_I",
                "Setting K_L",
            ],
        ),
        (
            "src/a.py",
            "a = os.environ[\"A_B\"]\nc = os.environ.get(\"C_D\", \"e\")\nf = os.getenv('F_G')\nos.environ[\"H_I\"] = j\nif \"K_L\" in os.environ:\n    pass\nm = environ[\"M_N\"]\n",
            &["Setting A_B", "Setting C_D", "Setting F_G", "Setting K_L"],
        ),
        (
            "src/a.rs",
            "fn a() {\n    let b = std::env::var(\"B_C\");\n    let d = env::var_os(\"D_E\");\n    env::set_var(\"F_G\", h);\n    let i = env!(\"CARGO_J\");\n}\n",
            &["Setting B_C", "Setting D_E"],
        ),
    ]);
}

#[test]
fn a_program_that_is_started_is_seen() {
    check(&[
        (
            "src/a.go",
            "package a\n\nfunc b() {\n\texec.Command(\"git\", \"status\")\n\texec.CommandContext(ctx, \"/usr/bin/ssh\", c)\n\texec.Command(d, e)\n\texec.Command(\"sh\", \"-c\", f)\n\texec.LookPath(\"g\")\n}\n",
            &[
                "Program git",
                "Program ssh",
                "ProgramBuilt exec.Command(d, e)",
                "Shell exec.Command(\"sh\", \"-c\", f)",
            ],
        ),
        (
            "src/a.ts",
            "import { spawn, execSync } from 'node:child_process';\nimport cp from 'child_process';\nspawn('git', ['status']);\ncp.execFile(a, b);\nexecSync(`rm ${c}`);\nspawn('ls', { shell: true });\nexec(i, ['j']);\nconst d = /e/.exec(f);\ng.exec('h');\n",
            &[
                "Program git",
                "ProgramBuilt cp.execFile(a, b);",
                "ProgramBuilt exec(i, ['j']);",
                "Shell execSync(`rm ${c}`);",
                "Shell spawn('ls', { shell: true });",
            ],
        ),
        (
            "src/a.py",
            "subprocess.run([\"git\", \"status\"], check=True)\nsubprocess.Popen(a)\nsubprocess.run(\"ls | wc\", shell=True)\nos.system(b)\nasyncio.create_subprocess_exec(\"ssh\", c)\n",
            &[
                "Program git",
                "Program ssh",
                "ProgramBuilt subprocess.Popen(a)",
                "Shell subprocess.run(\"ls | wc\", shell=True)",
                "Shell os.system(b)",
            ],
        ),
        (
            "src/a.rs",
            "use std::process::Command;\n\nfn a() {\n    Command::new(\"git\").arg(\"status\");\n    Command::new(b);\n    process::Command::new(\"sh\").arg(\"-c\").arg(c);\n}\n",
            &[
                "Program git",
                "ProgramBuilt Command::new(b);",
                "Shell process::Command::new(\"sh\").arg(\"-c\").arg(c);",
            ],
        ),
        // A command line of the program's own, and what isn't Node's.
        (
            "src/b.rs",
            "use clap::{Arg, Command};\n\nfn a() {\n    Command::new(\"git\").arg(Arg::new(\"b\"));\n}\n",
            &[],
        ),
        (
            "src/b.ts",
            "import { spawn } from 'xstate';\nspawn('a');\nexec('b');\n",
            &[],
        ),
    ]);
}

#[test]
fn files_that_are_written_are_seen() {
    check(&[
        (
            "src/a.go",
            "package a\n\nfunc b() {\n\tos.WriteFile(c, d, 0o600)\n\tos.OpenFile(e, os.O_CREATE|os.O_WRONLY, 0o600)\n\tos.OpenFile(f, os.O_RDONLY, 0)\n\tos.RemoveAll(g)\n\tos.Chmod(h, 0o777)\n\tos.ReadFile(i)\n\tj.Remove(k)\n}\n",
            &[
                "FileWritten os.WriteFile(c, d, 0o600)",
                "FileWritten os.OpenFile(e, os.O_CREATE|os.O_WRONLY, 0o600)",
                "FileDeleted os.RemoveAll(g)",
                "PermissionChanged os.Chmod(h, 0o777)",
            ],
        ),
        (
            "src/a.ts",
            "import { writeFile } from 'node:fs/promises';\nimport fs from 'fs';\nawait writeFile(a, b);\nfs.rmSync(c);\nfs.promises.chmod(d, 0o777);\nfs.readFileSync(e);\nf.rm(g);\n",
            &[
                "FileWritten await writeFile(a, b);",
                "FileDeleted fs.rmSync(c);",
                "PermissionChanged fs.promises.chmod(d, 0o777);",
            ],
        ),
        (
            "src/b.ts",
            "import { a } from 'b';\nwriteFile(c);\nunlink(d);\n",
            &[],
        ),
        (
            "src/a.py",
            "with open(a, \"w\") as f:\n    pass\nopen(b)\nopen(c, \"rb\")\nopen(c, mode=\"ab\")\nd.write_text(e)\nshutil.rmtree(f)\nos.chmod(g, 0o777)\n",
            &[
                "FileWritten with open(a, \"w\") as f:",
                "FileWritten open(c, mode=\"ab\")",
                "FileWritten d.write_text(e)",
                "FileDeleted shutil.rmtree(f)",
                "PermissionChanged os.chmod(g, 0o777)",
            ],
        ),
        (
            "src/a.rs",
            "fn a() {\n    std::fs::write(b, c);\n    File::create(d);\n    fs::remove_dir_all(e);\n    fs::set_permissions(f, g);\n    fs::read(h);\n    i.write(j);\n}\n",
            &[
                "FileWritten std::fs::write(b, c);",
                "FileWritten File::create(d);",
                "FileDeleted fs::remove_dir_all(e);",
                "PermissionChanged fs::set_permissions(f, g);",
            ],
        ),
    ]);
}

#[test]
fn text_that_is_run_is_seen() {
    check(&[
        (
            "src/a.ts",
            "eval(a);\nnew Function('b', c);\nvm.runInNewContext(d);\nredis.eval(e);\nconst f = evaluate(g);\n",
            &[
                "TextRun eval(a);",
                "TextRun new Function('b', c);",
                "TextRun vm.runInNewContext(d);",
            ],
        ),
        (
            "src/a.py",
            "exec(a)\neval(b)\ncursor.exec(c)\nmodel.eval()\nast.literal_eval(d)\n",
            &["TextRun exec(a)", "TextRun eval(b)"],
        ),
    ]);
}

#[test]
fn html_that_is_not_escaped_is_seen() {
    check(&[
        (
            "src/a.tsx",
            "const a = <div dangerouslySetInnerHTML={{ __html: b }} />;\nc.innerHTML = d;\nc.innerHTML = '';\nc.innerHTML = sanitizeHtml(d);\nstyle.innerHTML = `${d}`;\nif (c.innerHTML === e) {\n}\n",
            &[
                "HtmlUnescaped const a = <div dangerouslySetInnerHTML={{ __html: b }} />;",
                "HtmlUnescaped c.innerHTML = d;",
            ],
        ),
        (
            "src/a.go",
            "package a\n\nfunc b() {\n\treturn template.HTML(c)\n}\n\nvar d = template.HTML(\"<br>\")\nvar e = template.HTML(html.EscapeString(f))\n",
            &["HtmlUnescaped return template.HTML(c)"],
        ),
        (
            "src/a.py",
            "a = mark_safe(b)\nc = mark_safe(\"<br>\")\n",
            &["HtmlUnescaped a = mark_safe(b)"],
        ),
    ]);
}

#[test]
fn a_safety_that_is_turned_off_is_seen() {
    check(&[
        (
            "src/a.go",
            "package a\n\nfunc b() {\n\tc := &tls.Config{InsecureSkipVerify: true}\n\tc.InsecureSkipVerify = true\n\td := &tls.Config{InsecureSkipVerify: false}\n\tf := ssh.InsecureIgnoreHostKey()\n\tg := unsafe.Pointer(h)\n\tw.Header().Set(\"Access-Control-Allow-Origin\", \"*\")\n\tw.Header().Set(\"Access-Control-Allow-Origin\", i)\n}\n",
            &[
                "SafetyOff InsecureSkipVerify",
                "SafetyOff InsecureSkipVerify",
                "SafetyOff InsecureIgnoreHostKey",
                "SafetyOff unsafe.Pointer",
                "SafetyOff Access-Control-Allow-Origin",
            ],
        ),
        (
            "src/a.ts",
            "const a = new Agent({ rejectUnauthorized: false });\nconst b = new Agent({ rejectUnauthorized: true });\nprocess.env.NODE_TLS_REJECT_UNAUTHORIZED = '0';\nc.setHeader('Access-Control-Allow-Origin', '*');\napp.use(cors({ origin: '*' }));\nconst d = { origin: '*' };\n",
            &[
                "SafetyOff rejectUnauthorized",
                "SafetyOff NODE_TLS_REJECT_UNAUTHORIZED",
                "SafetyOff Access-Control-Allow-Origin",
                "SafetyOff Access-Control-Allow-Origin",
            ],
        ),
        (
            "src/a.py",
            "requests.get(a, verify=False)\nrequests.get(a, verify=b)\nmodel.load(a, verify=False)\napp.add_middleware(CORSMiddleware, allow_origins=[\"*\"])\n@csrf_exempt\ndef c(d):\n    pass\n",
            &[
                "SafetyOff verify",
                "SafetyOff allow_origins",
                "SafetyOff csrf_exempt",
            ],
        ),
        (
            "src/a.rs",
            "fn a() {\n    unsafe { b() };\n    c.danger_accept_invalid_certs(true);\n}\n\nunsafe fn d() {}\n\nunsafe impl Send for E {}\n\n#[deny(unsafe_code)]\nfn f() {}\n",
            &[
                "SafetyOff unsafe",
                "SafetyOff danger_accept_invalid_certs",
                "SafetyOff unsafe",
                "SafetyOff unsafe",
            ],
        ),
    ]);
}

#[test]
fn a_secret_that_can_be_guessed_is_seen() {
    check(&[
        (
            "src/a.ts",
            "const token = Math.random().toString(36);\nconst delay = Math.random() * 100;\nconst a = createHash('md5').update(password);\nconst b = createHash('sha1').update(file);\n",
            &[
                "WeakSecret const token = Math.random().toString(36);",
                "WeakSecret const a = createHash('md5').update(password);",
            ],
        ),
        (
            "src/a.go",
            "package a\n\nimport \"math/rand\"\n\nfunc newSecret() int {\n\treturn rand.Intn(10)\n}\n\nfunc b() {\n\tc := md5.Sum(password)\n\td := md5.Sum(e)\n\tf := rand.Intn(g)\n}\n",
            &[
                "WeakSecret return rand.Intn(10)",
                "WeakSecret c := md5.Sum(password)",
            ],
        ),
        (
            "src/a.py",
            "password_hash = hashlib.md5(a)\nb = hashlib.md5(c)\nsession_token = random.choice(d)\n",
            &[
                "WeakSecret password_hash = hashlib.md5(a)",
                "WeakSecret session_token = random.choice(d)",
            ],
        ),
    ]);
    // Go's own that can't be guessed is called the same.
    let go = "package a\n\nimport \"crypto/rand\"\n\nfunc b() {\n\ttoken := rand.Int(c)\n}\n";
    assert_eq!(powers("src/b.go", go), [""; 0]);
}

#[test]
fn sql_made_of_text_and_a_variable_is_seen() {
    check(&[
        (
            "src/a.go",
            "package a\n\nfunc b() {\n\tq := \"SELECT * FROM \" + c\n\tq = fmt.Sprintf(\"DELETE FROM %s WHERE id = ?\", d)\n\tq = \"SELECT 1 \" + \"FROM e\"\n\tq = \"Select a file from \" + f\n\tq = \"SELECT 1 FROM e WHERE f IN (?\" + strings.Repeat(\",?\", g) + \")\"\n\terr := fmt.Errorf(\"INSERT INTO %s: %w\", g, err)\n}\n",
            &[
                "SqlJoined q := \"SELECT * FROM \" + c",
                "SqlJoined q = fmt.Sprintf(\"DELETE FROM %s WHERE id = ?\", d)",
            ],
        ),
        (
            "src/a.ts",
            "query(`SELECT * FROM a WHERE b = ${c}`);\nsql`SELECT * FROM a WHERE b = ${c}`;\nawait sql<A>`SELECT * FROM a WHERE b = ${c}`;\nquery('UPDATE a SET b = ' + c);\nquery(`DELETE FROM ${A_TABLE} WHERE ${escape.column('b')} = ?`);\nquery(`ALTER TABLE ${d} ADD e`);\nquery('SELECT * FROM a WHERE b = $1', [c]);\nt(`Select from ${d}`);\n",
            &[
                "SqlJoined query(`SELECT * FROM a WHERE b = ${c}`);",
                "SqlJoined query('UPDATE a SET b = ' + c);",
            ],
        ),
        (
            "src/a.py",
            "a.execute(f\"SELECT * FROM {b}\")\na.execute(\"DELETE FROM b WHERE c = %s\" % d)\na.execute(\"DELETE FROM b WHERE c = %s\", [d])\na.execute(\"SELECT * FROM {}\".format(e))\n",
            &[
                "SqlJoined a.execute(f\"SELECT * FROM {b}\")",
                "SqlJoined a.execute(\"DELETE FROM b WHERE c = %s\" % d)",
                "SqlJoined a.execute(\"SELECT * FROM {}\".format(e))",
            ],
        ),
        (
            "src/a.rs",
            "fn a() {\n    b(&format!(\"SELECT * FROM {c}\"));\n    b(&format!(\"SELECT * FROM {A_TABLE}\"));\n    d(\"SELECT * FROM {e}\");\n}\n",
            &["SqlJoined b(&format!(\"SELECT * FROM {c}\"));"],
        ),
    ]);
}

#[test]
fn a_route_is_seen() {
    check(&[
        (
            "src/a.go",
            "package a\n\nimport \"net/http\"\n\nfunc b(r chi.Router) {\n\thttp.HandleFunc(\"/a\", c)\n\tr.Get(\"/b/{id}\", func(w http.ResponseWriter, r *http.Request) {})\n\tr.Post(\"/c\", d.e)\n\tmux.Handle(\"GET /d\", f)\n\tclient.Get(\"/e\", &g)\n\tcache.Get(\"h\")\n}\n",
            &[
                "RouteAdded /a",
                "RouteAdded GET /b/{id}",
                "RouteAdded POST /c",
                "RouteAdded GET /d",
            ],
        ),
        (
            "src/a.ts",
            "app.get('/a', (c) => c.text('b'));\nrouter.post('/c', handler);\nthis.app.put('/d', auth, handler);\naxios.get('/e', { f });\napp.get('env');\nmap.get('/g');\n",
            &[
                "RouteAdded GET /a",
                "RouteAdded POST /c",
                "RouteAdded PUT /d",
            ],
        ),
        (
            "app/api/users/route.ts",
            "export async function GET() {}\nexport const POST = handle;\nexport const dynamic = 'a';\n",
            &["RouteAdded GET /api/users", "RouteAdded POST /api/users"],
        ),
        (
            "app/og/route.tsx",
            "export async function GET() {}\n",
            &["RouteAdded GET /og"],
        ),
        (
            "app/og/route.jsx",
            "export async function GET() {}\n",
            &["RouteAdded GET /og"],
        ),
        (
            "src/a.py",
            "@app.get(\"/a\")\ndef b():\n    pass\n\n@bp.route(\"/c\", methods=[\"POST\"])\ndef d():\n    pass\n\n@lru_cache(\"/e\")\ndef f():\n    client.get(\"/g\")\n",
            &["RouteAdded GET /a", "RouteAdded /c"],
        ),
        (
            "app/urls.py",
            "urlpatterns = [\n    path(\"a/\", views.b),\n]\n",
            &["RouteAdded a/"],
        ),
        (
            "src/a.rs",
            "fn a() -> Router {\n    Router::new().route(\"/b\", get(c))\n}\n",
            &["RouteAdded /b"],
        ),
    ]);
}

#[test]
fn a_route_whose_handler_changes_is_not_new() {
    let old = "app.get('/a', b);\n";
    assert_eq!(
        told(&[("src/a.ts", old, "app.get('/a', auth, b);\n")]),
        [""; 0]
    );
    assert_eq!(
        told(&[("src/a.ts", old, "app.get('/c', b);\n")]),
        ["RouteAdded GET /c"]
    );
}

#[test]
fn a_port_and_a_cookie_are_seen() {
    check(&[
        (
            "src/a.go",
            "package a\n\nfunc b() {\n\thttp.ListenAndServe(\":80\", c)\n\tnet.Listen(\"tcp\", d)\n\thttp.SetCookie(w, e)\n}\n",
            &[
                "Listens http.ListenAndServe(\":80\", c)",
                "Listens net.Listen(\"tcp\", d)",
                "CookieSet http.SetCookie(w, e)",
            ],
        ),
        (
            "src/a.ts",
            "app.listen(3000);\nserver.listen(port, () => {});\nevents.listen('a');\nres.cookie('b', c);\ndocument.cookie = d;\n",
            &[
                "Listens app.listen(3000);",
                "Listens server.listen(port, () => {});",
                "CookieSet res.cookie('b', c);",
                "CookieSet document.cookie = d;",
            ],
        ),
        (
            "src/a.py",
            "uvicorn.run(a)\nresponse.set_cookie(\"b\", c)\n",
            &[
                "Listens uvicorn.run(a)",
                "CookieSet response.set_cookie(\"b\", c)",
            ],
        ),
        (
            "src/a.rs",
            "fn a() {\n    TcpListener::bind(b);\n}\n",
            &["Listens TcpListener::bind(b);"],
        ),
    ]);
}

#[test]
fn what_runs_in_the_background_is_seen() {
    check(&[
        (
            "src/a.go",
            "package a\n\nfunc b() {\n\tgo c()\n\tgo func() {\n\t\td()\n\t}()\n\te := time.NewTicker(f)\n}\n",
            &[
                "Background go c()",
                "Background go func() {",
                "Timed e := time.NewTicker(f)",
            ],
        ),
        (
            "src/a.ts",
            "new Worker(new URL('./a.ts', import.meta.url));\nsetInterval(b, 1000);\ncron.schedule('* * * * *', c);\nsetTimeout(d, 0);\n",
            &[
                "Background new Worker(new URL('./a.ts', import.meta.url));",
                "Timed setInterval(b, 1000);",
                "Timed cron.schedule('* * * * *', c);",
            ],
        ),
        (
            "src/a.py",
            "threading.Thread(target=a).start()\n@shared_task\ndef b():\n    pass\n",
            &[
                "Background threading.Thread(target=a).start()",
                "Background @shared_task",
            ],
        ),
        (
            "src/a.rs",
            "fn a() {\n    thread::spawn(move || b());\n    tokio::spawn(c());\n    let d = tokio::time::interval(e);\n}\n",
            &[
                "Background thread::spawn(move || b());",
                "Background tokio::spawn(c());",
                "Timed let d = tokio::time::interval(e);",
            ],
        ),
    ]);
}

/// A name the file declares itself, as a React state setter, isn't the timer
/// or the cookie it shadows. An import of one, or a `require` of it, is
/// still one.
#[test]
fn a_power_the_file_declares_itself_is_not_seen() {
    let tsx = "const [interval, setInterval] = useState('month');\nconst [cookie, setCookie] = useState('');\nsetInterval('year');\nsetCookie('a');\nconst id = window.setInterval(tick, 1000);\n";
    assert_eq!(
        powers("src/a.tsx", tsx),
        ["Timed const id = window.setInterval(tick, 1000);"]
    );
    let declared = "function setInterval(a: number) {}\nsetInterval(1);\n";
    assert_eq!(powers("src/a.ts", declared), [""; 0]);
    let imported = "import { setInterval } from 'node:timers/promises';\nfor await (const a of setInterval(100)) {}\n";
    assert_eq!(
        powers("src/a.ts", imported),
        ["Timed for await (const a of setInterval(100)) {}"]
    );
    let required = "const { setInterval } = require('node:timers');\nsetInterval(a, 100);\n";
    assert_eq!(powers("src/a.js", required), ["Timed setInterval(a, 100);"]);
}

const REST: &str = "Ab3dE6gH9jK2mN5pQ8rT1vW4xY7zB0cD3fG6";

/// What's made of parts, so that no one who looks for keys finds one here.
fn key(of: &str, rest: &str) -> String {
    format!("{of}{rest}")
}

#[test]
fn a_secret_is_seen_and_never_told() {
    let rest = REST;
    for (path, line) in [
        ("src/a.ts", key("const a = 'ghp_", rest) + "'; // TODO: b\n"),
        ("scripts/a.ts", key("const a = 'ghp_", rest) + "';\n"),
        (
            "src/a.go",
            key("var a = \"AKIA", "Q3ZJ7WPX2MNB5KTR") + "\"\n",
        ),
        ("a.yaml", key("a: xoxb-", &rest[..30]) + "\n"),
        (".env", key("STRIPE=sk_live_", rest) + "\n"),
        (
            "a.pem",
            key("-----BEGIN RSA PRIVATE ", "KEY-----\n") + rest + rest + "\n",
        ),
    ] {
        let all = all(&[(path, "", &line)]);
        let secrets = all
            .iter()
            .filter(|fact| format!("{:?}", fact.kind).starts_with("Secret"));
        assert_eq!(secrets.count(), 1, "{path} {all:?}");
        let told = format!("{all:?}");
        for part in [&rest[8..20], "7WPX2MNB"] {
            assert!(!told.contains(part), "{path} {told}");
        }
        assert_eq!(told_in("tests", path, &line), [""; 0]);
    }
    // What's only called a secret isn't one: a key is told by its shape.
    for (path, line) in [
        ("src/a.py", key("api_secret = \"", rest) + "\"\n"),
        ("src/a.json", key("{ \"clientSecret\": \"", rest) + "\" }\n"),
    ] {
        let all = all(&[(path, "", &line)]);
        assert!(
            all.iter().all(|fact| fact.kind != Kind::Secret),
            "{path} {all:?}"
        );
    }
}

/// Nor by a fact that's of something else.
#[test]
fn a_secret_in_a_declaration_is_not_told() {
    let old = key("export function a(b: number, c = 'ghp_", REST) + "') {\n  d();\n}\n";
    let new = "export function a(b: string) {\n  d();\n}\n";
    let [facts, look] = in_all(&[("src/a.ts", &old)], &[("src/a.ts", new)]);
    let told = format!("{facts:?} {look:?}");
    assert!(told.contains("c = 'ghp_…'"), "{told}");
    assert!(!told.contains(&REST[8..20]), "{told}");
}

fn told_in(folder: &str, path: &str, text: &str) -> Vec<String> {
    let mut powers = powers(&format!("{folder}/{path}"), text);
    powers.retain(|of| of.starts_with("Secret"));
    powers
}

#[test]
fn what_only_reads_like_a_secret_is_not_seen() {
    let hash = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";
    for (path, text) in [
        ("src/a.ts", "const token = 'the-name-of-the-token-in-the-store';\nconst secretName = 'projects/a1/secrets/b2/versions/c3';\nconst password = t('login.password.placeholder.2');\nconst tokenKey = 'ACCESS_TOKEN_SECRET_KEY_V2';\nconst a = 'ghp_xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx';\n".to_owned()),
        ("src/a.py", format!("sha = \"{hash}\"\ntoken = \"your-token-goes-here-1234567890\"\n")),
        ("src/b.rs", key("#[cfg(test)]\nmod tests {\n    const A: &str = \"ghp_", REST) + "\";\n}\n"),
        ("src/b.py", key("def a():\n    \"\"\"Takes a token.\n\n    b(token=\"", REST) + "\")\n    \"\"\"\n"),
        ("src/c.ts", "const aTokenAddress = '0x36Ab3dE6gH9jK2mN5pQ8rT1vW4xY7zB0cD3fG6';\n".to_owned()),
        ("src/b.ts", key("const a = '-----BEGIN PRIVATE ", "KEY-----';\nif (b.startsWith(a)) {\n}\n")),
        ("src/a.go", "var a = \"AKIAIOSFODNN7EXAMPLE\"\nconst tokenURL = \"https://acme.io/Oauth2/v1/token\"\n".to_owned()),
    ] {
        let mut powers = powers(path, &text);
        powers.retain(|of| of.starts_with("Secret"));
        assert_eq!(powers, [""; 0], "{path}");
    }
}

/// One that's swapped for another is new, and one that's still there isn't,
/// though its line is.
#[test]
fn what_has_a_name_is_new_by_it() {
    let get = |name: &str| format!("const a = process.env.{name};\n");
    let path = "src/a.ts";
    let [one, two] = [get("ONE"), get("TWO")];
    assert_eq!(told(&[(path, &one, &two)]), ["Setting TWO"]);
    let edited = one.replace("const a", "let b");
    assert_eq!(told(&[(path, &one, &edited)]), [""; 0]);
    let twice = one.clone() + "\n\n\n\n\n\n\n\n\n" + &edited;
    assert_eq!(told(&[(path, &one, &twice)]), [""; 0]);
    let moved = [(path, &*one, ""), ("src/b.ts", "", &*twice)];
    assert_eq!(told(&moved), [""; 0]);
    assert_eq!(told(&[("src/b.ts", "", &twice)]), ["Setting ONE"]);
}

/// With all the code read, what no other code has is told apart.
#[test]
fn the_first_of_its_kind_is_seen() {
    let there = "fetch('https://old.acme.io/');\nspawn('git');\nconst a = process.env.OLD_ONE;\nconst b = { rejectUnauthorized: false };\n";
    let opens = "import { spawn } from 'child_process';\n";
    let more = format!(
        "{opens}{}",
        there.replace("rejectUnauthorized: false", "strictSSL: false")
    );
    let new = format!(
        "{opens}{}",
        there
            .replace("old", "new")
            .replace("OLD", "NEW")
            .replace("git", "ssh")
    )
    .replace("rejectUnauthorized", "contextIsolation");
    let [there, new] = [format!("{opens}{there}"), new];
    let test = "it('a', () => {\n  expect(process.env.NEW_ONE).toBe('https://new.acme.io');\n});\n";
    let old = [("src/a.ts", &*there)];
    let [facts, look] = in_all(
        &old,
        &[
            ("src/a.ts", &there),
            ("src/b.ts", &new),
            ("src/c.ts", &more),
            ("tests/a.test.ts", test),
        ],
    );
    let mut told: Vec<String> = [facts, look]
        .concat()
        .iter()
        .filter_map(|of| {
            let (kind, _) = of.split_once(' ')?;
            let (_, about) = of.rsplit_once(' ')?;
            Some(format!("{kind} {about}"))
        })
        .filter(|of| !of.starts_with("Test"))
        .collect();
    told.sort_unstable();
    assert_eq!(
        told,
        [
            "Host old.acme.io",
            "HostFirst new.acme.io",
            "Program git",
            "ProgramFirst ssh",
            "SafetyOffFirst contextIsolation",
            "SafetyOffFirst strictSSL",
            "Setting OLD_ONE",
            "SettingFirst NEW_ONE",
        ]
    );
}
