//! Finds the commands a shell script runs. The scripts are untrusted and parsers recurse, so
//! this runs in a process of its own: see `scan`.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;
use std::process::Stdio;
use std::sync::LazyLock;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use brush_parser::ast::{
    AndOr, AndOrList, AssignmentName, AssignmentValue, Command, CommandPrefixOrSuffixItem as Item, CompoundCommand, CompoundList,
    ExtendedTestExpr, IoFileRedirectTarget, IoRedirect, Pipeline, SimpleCommand,
};
use brush_parser::word::{WordPiece, WordPieceWithSource};
use brush_parser::{Parser, ParserOptions, word};
use regex::Regex;
use tokio::io::AsyncWriteExt;

const MAX_SCRIPT: usize = 4 << 20;
const TIMEOUT: Duration = Duration::from_secs(20);

/// What the shell itself does, and coreutils, grep and sed, without which no system boots.
const ALWAYS_THERE: &str = ". : [ [[ alias bg bind break builtin caller case cd command compgen complete compopt continue \
    coproc declare dirs disown echo enable eval exec exit export false fc fg function getopts hash help history jobs kill let \
    local logout mapfile popd print printf pushd pwd read readarray readonly return select set shift shopt source suspend test \
    time times trap true type typeset ulimit umask unalias unset until wait whence \
    arch b2sum base32 base64 basename basenc cat chcon chgrp chmod chown chroot cksum comm cp csplit cut date dd df dir \
    dircolors dirname du env expand expr factor fmt fold groups head hostid id install join link ln logname ls md5sum mkdir \
    mkfifo mknod mktemp mv nice nl nohup nproc numfmt od paste pathchk pinky pr printenv ptx readlink realpath rm rmdir runcon \
    seq sha1sum sha224sum sha256sum sha384sum sha512sum shred shuf sleep sort split stat stdbuf stty sum sync tac tail tee \
    timeout touch tr truncate tsort tty uname unexpand uniq unlink users vdir wc who whoami yes egrep fgrep grep sed sh";

/// Commands that run the command they are given, and their options that take a value.
const WRAPPERS: &[(&str, &[&str])] = &[
    ("builtin", &[]),
    ("command", &[]),
    ("doas", &["-u", "-C"]),
    ("env", &["-u", "-C", "-S", "--unset", "--chdir"]),
    ("exec", &["-a"]),
    ("ionice", &["-c", "-n", "-p"]),
    ("nice", &["-n"]),
    ("nohup", &[]),
    ("setsid", &[]),
    ("stdbuf", &["-i", "-o", "-e"]),
    ("sudo", &["-u", "-g", "-h", "-p", "-C", "-D", "-R", "-T"]),
    ("time", &["-f", "-o"]),
    ("timeout", &["-k", "-s"]),
    ("xargs", &["-I", "-L", "-n", "-P", "-s", "-d", "-a", "-E"]),
];

static DURATION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9.]+[smhd]?$").expect("valid regex"));
static VARIABLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^"?\$\{?([A-Za-z_][A-Za-z0-9_]*)\}?"?$"#).expect("valid regex"));
static DEFAULT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)^\$\{[!#]?(?:[A-Za-z0-9_]+|[@*?$!-])(?:\[[^\]]*\])?:?[-=+?](.*)\}$").expect("valid regex"));

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Commands {
    /// Whether a command always runs, as far as the script shows, or only in some branch.
    pub runs: BTreeMap<String, bool>,
    pub functions: BTreeSet<String>,
}

impl Commands {
    /// External commands, given the functions that other files define too.
    pub fn external<'c>(&'c self, functions: &'c BTreeSet<String>) -> impl Iterator<Item = (&'c str, bool)> {
        static KNOWN: LazyLock<BTreeSet<&str>> = LazyLock::new(|| ALWAYS_THERE.split_whitespace().collect());
        self.runs
            .iter()
            .filter(|(n, _)| !KNOWN.contains(n.as_str()) && !self.functions.contains(*n) && !functions.contains(*n))
            .map(|(n, always)| (n.as_str(), *always))
    }
}

/// Parses a script in a child process, which may crash or hang without harm.
pub async fn scan(script: &[u8]) -> Result<Commands> {
    let mut child = tokio::process::Command::new(std::env::current_exe()?)
        .arg("shell-commands")
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    let mut input = child.stdin.take().context("stdin")?;
    let work = async {
        let feed = async {
            input.write_all(script).await.ok();
            drop(input);
        };
        tokio::join!(feed, child.wait_with_output()).1
    };
    let out = tokio::time::timeout(TIMEOUT, work).await.context("took too long")??;
    if !out.status.success() {
        bail!("cannot be parsed");
    }
    let mut c = Commands::default();
    for l in String::from_utf8(out.stdout)?.lines() {
        match l.split_once('\t').context("unexpected output")? {
            ("always", n) => drop(c.runs.insert(n.into(), true)),
            ("sometimes", n) => drop(c.runs.insert(n.into(), false)),
            ("function", n) => drop(c.functions.insert(n.into())),
            _ => bail!("unexpected output"),
        }
    }
    Ok(c)
}

/// The child's side of `scan`.
pub fn main() -> Result<()> {
    let mut script = Vec::new();
    std::io::Read::read_to_end(&mut std::io::Read::take(std::io::stdin(), MAX_SCRIPT as u64 + 1), &mut script)?;
    if script.len() > MAX_SCRIPT {
        bail!("too large");
    }
    let c = commands(&String::from_utf8_lossy(&script))?;
    c.runs.iter().for_each(|(n, always)| println!("{}\t{n}", if *always { "always" } else { "sometimes" }));
    c.functions.iter().for_each(|n| println!("function\t{n}"));
    Ok(())
}

pub fn commands(script: &str) -> Result<Commands> {
    let mut w = Walk { options: ParserOptions::default(), ..Default::default() };
    w.script(script, true)?;
    // GPG=gpg; $GPG --decrypt
    for (function, name, used) in std::mem::take(&mut w.from_variables) {
        w.function = function;
        for (_, value, set) in w.values.clone().into_iter().filter(|(n, _, _)| *n == name) {
            let words: Vec<Option<String>> = value.split_whitespace().map(|v| Some(v.into())).collect();
            w.runs(&words, used && set);
        }
    }
    // A function counts as run if the script itself calls it, in whatever branch: that is how
    // scripts choose between their subcommands. Within functions, branches are exceptions.
    let calls: Vec<&Call> =
        w.calls.iter().filter(|c| w.functions.contains(&c.name) && c.function.as_deref() != Some(&c.name)).collect();
    let mut run: BTreeSet<&str> =
        w.functions.iter().map(String::as_str).filter(|f| !calls.iter().any(|c| c.name == *f)).collect();
    loop {
        let before = run.len();
        for c in &calls {
            if c.function.as_deref().is_none_or(|f| c.always && run.contains(f)) {
                run.insert(&c.name);
            }
        }
        if run.len() == before {
            break;
        }
    }
    let mut runs: BTreeMap<String, bool> = BTreeMap::new();
    for c in &w.calls {
        *runs.entry(c.name.clone()).or_default() |= c.always && c.function.as_deref().is_none_or(|f| run.contains(f));
    }
    Ok(Commands { runs, functions: w.functions.clone() })
}

struct Call {
    /// The function it is in.
    function: Option<String>,
    name: String,
    always: bool,
}

#[derive(Default)]
struct Walk {
    options: ParserOptions,
    /// The function being read.
    function: Option<String>,
    functions: BTreeSet<String>,
    calls: Vec<Call>,
    /// Variables with a fixed text, and whether they always get it.
    values: Vec<(String, String, bool)>,
    /// Variables that are used as a command, and whether that always happens.
    from_variables: Vec<(Option<String>, String, bool)>,
}

impl Walk {
    fn script(&mut self, text: &str, always: bool) -> Result<()> {
        let program = Parser::new(Cursor::new(text), &self.options).parse_program().map_err(|e| anyhow!("{e}"))?;
        program.complete_commands.iter().for_each(|l| self.list(l, always));
        Ok(())
    }

    fn list(&mut self, l: &CompoundList, always: bool) {
        l.0.iter().for_each(|i| self.and_or(&i.0, always));
    }

    fn and_or(&mut self, l: &AndOrList, always: bool) {
        self.pipeline(&l.first, always);
        // "[ -x tool ] && tool" and "tool || other" run the second one only sometimes.
        let mut sure = always && !is_test(&l.first);
        for next in &l.additional {
            let (AndOr::And(p) | AndOr::Or(p)) = next;
            sure &= matches!(next, AndOr::And(_));
            self.pipeline(p, sure);
            sure &= !is_test(p);
        }
    }

    fn pipeline(&mut self, p: &Pipeline, always: bool) {
        p.seq.iter().for_each(|c| self.command(c, always));
    }

    fn command(&mut self, c: &Command, always: bool) {
        match c {
            Command::Simple(s) => self.simple(s, always),
            Command::Compound(c, redirects) => {
                self.compound(c, always);
                redirects.iter().flat_map(|r| &r.0).for_each(|r| self.redirect(r, always));
            }
            Command::Function(f) => {
                self.functions.insert(f.fname.value.clone());
                let outer = self.function.replace(f.fname.value.clone());
                self.compound(&f.body.0, true);
                self.function = outer;
            }
            #[allow(unreachable_patterns)]
            _ => {}
        }
    }

    fn compound(&mut self, c: &CompoundCommand, always: bool) {
        match c {
            CompoundCommand::Arithmetic(a) => self.word(&a.expr.value, always),
            CompoundCommand::ArithmeticForClause(f) => self.list(&f.body.list, always),
            CompoundCommand::BraceGroup(g) => self.list(&g.list, always),
            CompoundCommand::Subshell(s) => self.list(&s.list, always),
            CompoundCommand::ForClause(f) => {
                f.values.iter().flatten().for_each(|w| self.word(&w.value, always));
                self.list(&f.body.list, always);
            }
            CompoundCommand::CaseClause(c) => {
                self.word(&c.value.value, always);
                c.cases.iter().filter_map(|i| i.cmd.as_ref()).for_each(|l| self.list(l, false));
            }
            CompoundCommand::IfClause(i) => {
                self.list(&i.condition, always);
                self.list(&i.then, false);
                for e in i.elses.iter().flatten() {
                    e.condition.iter().for_each(|l| self.list(l, false));
                    self.list(&e.body, false);
                }
            }
            CompoundCommand::WhileClause(l) | CompoundCommand::UntilClause(l) => {
                self.list(&l.0, always);
                self.list(&l.1.list, always);
            }
            CompoundCommand::Coprocess(c) => self.command(&c.body, always),
            CompoundCommand::ExtendedTest(t) => self.test(&t.expr, always),
        }
    }

    fn test(&mut self, t: &ExtendedTestExpr, always: bool) {
        match t {
            ExtendedTestExpr::And(a, b) | ExtendedTestExpr::Or(a, b) => {
                self.test(a, always);
                self.test(b, always);
            }
            ExtendedTestExpr::Not(a) | ExtendedTestExpr::Parenthesized(a) => self.test(a, always),
            ExtendedTestExpr::UnaryTest(_, w) => self.word(&w.value, always),
            ExtendedTestExpr::BinaryTest(_, a, b) => {
                self.word(&a.value, always);
                self.word(&b.value, always);
            }
        }
    }

    fn redirect(&mut self, r: &IoRedirect, always: bool) {
        match r {
            IoRedirect::File(_, _, IoFileRedirectTarget::Filename(w) | IoFileRedirectTarget::Duplicate(w)) => {
                self.word(&w.value, always);
            }
            IoRedirect::File(_, _, IoFileRedirectTarget::ProcessSubstitution(_, s)) => self.list(&s.list, always),
            IoRedirect::File(..) => {}
            IoRedirect::HereDocument(_, d) if d.requires_expansion => {
                if let Ok(pieces) = word::parse_heredoc(&d.doc.value, &self.options) {
                    self.pieces(&d.doc.value, &pieces, always);
                }
            }
            IoRedirect::HereDocument(..) => {}
            IoRedirect::HereString(_, w) | IoRedirect::OutputAndError(w, _) => self.word(&w.value, always),
        }
    }

    fn simple(&mut self, s: &SimpleCommand, always: bool) {
        let mut words: Vec<Option<String>> = Vec::new();
        let items = |i: Option<&Vec<Item>>| i.cloned().unwrap_or_default();
        let prefix = items(s.prefix.as_ref().map(|p| &p.0));
        let suffix = items(s.suffix.as_ref().map(|p| &p.0));
        if let Some(w) = &s.word_or_name {
            self.word(&w.value, always);
            words.push(self.literal(&w.value));
            if let Some(v) = VARIABLE.captures(&w.value) {
                self.from_variables.push((self.function.clone(), v[1].into(), always));
            }
        }
        for (i, in_suffix) in prefix.iter().map(|i| (i, false)).chain(suffix.iter().map(|i| (i, true))) {
            match i {
                Item::IoRedirect(r) => self.redirect(r, always),
                Item::ProcessSubstitution(_, s) => self.list(&s.list, always),
                Item::Word(w) => {
                    self.word(&w.value, always);
                    words.push(self.literal(&w.value));
                }
                Item::AssignmentWord(a, w) => {
                    match &a.value {
                        AssignmentValue::Scalar(v) => {
                            self.word(&v.value, always);
                            if let (AssignmentName::VariableName(n), Some(text)) = (&a.name, self.literal(&v.value)) {
                                self.values.push((n.clone(), text, always));
                            }
                        }
                        AssignmentValue::Array(v) => v.iter().for_each(|(_, v)| self.word(&v.value, always)),
                    }
                    if in_suffix {
                        words.push(self.literal(&w.value));
                    }
                }
            }
        }
        self.runs(&words, always);
    }

    /// Notes the command, and follows it into the command it runs. Words that are only known
    /// at run time are None.
    fn runs(&mut self, words: &[Option<String>], always: bool) {
        let Some(Some(first)) = words.first() else { return };
        let name = match first.rsplit_once('/') {
            None => first.as_str(),
            Some(("/bin" | "/usr/bin" | "/sbin" | "/usr/sbin", n)) => n,
            Some(_) => return,
        };
        let plain = |c: char| c.is_ascii_alphanumeric() || "+-._[:".contains(c);
        if name.is_empty() || !name.chars().all(plain) {
            return;
        }
        self.calls.push(Call { function: self.function.clone(), name: name.into(), always });
        let args = &words[1..];
        let arg = |i: usize| args.get(i).and_then(|a| a.as_deref());
        match name {
            // Only asks whether these exist, so the script can do without them.
            "command" if matches!(arg(0), Some("-v" | "-V")) => self.asks(&args[1..]),
            "type" | "which" | "hash" | "whence" => self.asks(args),
            "sh" | "bash" | "dash" | "ksh" => {
                let at = args.iter().position(|a| a.as_deref().is_some_and(|a| a.starts_with('-') && a.ends_with('c')));
                if let Some(text) = at.and_then(|i| arg(i + 1)) {
                    self.script(text, always).ok();
                }
            }
            "trap" => {
                if let Some(text) = arg(0).filter(|t| !t.starts_with('-')) {
                    self.script(text, always).ok();
                }
            }
            "find" => {
                for (i, _) in
                    args.iter().enumerate().filter(|(_, a)| matches!(a.as_deref(), Some("-exec" | "-execdir" | "-ok" | "-okdir")))
                {
                    self.runs(&args[i + 1..], always);
                }
            }
            _ => {
                let Some((_, valued)) = WRAPPERS.iter().find(|(w, _)| *w == name) else { return };
                let mut i = 0;
                while let Some(Some(a)) = args.get(i) {
                    let assigns = name != "exec" && a.contains('=');
                    if valued.contains(&a.as_str()) {
                        i += 2;
                    } else if a.starts_with('-') || assigns || (name == "timeout" && DURATION.is_match(a)) {
                        i += 1;
                    } else {
                        return self.runs(&args[i..], always);
                    }
                }
            }
        }
    }

    fn asks(&mut self, names: &[Option<String>]) {
        for n in names.iter().flatten().filter(|n| !n.starts_with('-')) {
            self.runs(&[Some(n.clone())], false);
        }
    }

    /// Follows command substitutions in a word.
    fn word(&mut self, text: &str, always: bool) {
        if text.contains(['$', '`'])
            && let Ok(pieces) = word::parse(text, &self.options)
        {
            self.pieces(text, &pieces, always);
        }
    }

    fn pieces(&mut self, text: &str, pieces: &[WordPieceWithSource], always: bool) {
        for p in pieces {
            match &p.piece {
                WordPiece::DoubleQuotedSequence(inner) | WordPiece::GettextDoubleQuotedSequence(inner) => {
                    self.pieces(text, inner, always);
                }
                WordPiece::CommandSubstitution(s) | WordPiece::BackquotedCommandSubstitution(s) => {
                    self.script(s, always).ok();
                }
                WordPiece::ArithmeticExpression(e) => self.word(&e.value, always),
                // The default in ${x:-$(command)} is only used sometimes.
                WordPiece::ParameterExpansion(_) => {
                    let inner = text.get(p.start_index..p.end_index).and_then(|s| DEFAULT.captures(s)).map(|c| c[1].to_string());
                    if let Some(inner) = inner {
                        self.word(&inner, false);
                    }
                }
                _ => {}
            }
        }
    }

    /// The word, if it does not depend on anything at run time.
    fn literal(&self, text: &str) -> Option<String> {
        fn join(pieces: &[WordPieceWithSource]) -> Option<String> {
            pieces
                .iter()
                .map(|p| match &p.piece {
                    WordPiece::Text(s) | WordPiece::SingleQuotedText(s) => Some(s.clone()),
                    WordPiece::EscapeSequence(s) => Some(s.strip_prefix('\\').unwrap_or(s).into()),
                    WordPiece::DoubleQuotedSequence(inner) => join(inner),
                    _ => None,
                })
                .collect()
        }
        join(&word::parse(text, &self.options).ok()?)
    }
}

fn is_test(p: &Pipeline) -> bool {
    let [Command::Simple(s)] = p.seq.as_slice() else {
        return matches!(p.seq.as_slice(), [Command::Compound(CompoundCommand::ExtendedTest(_), _)]);
    };
    let name = s.word_or_name.as_ref().map(|w| w.value.as_str());
    matches!(name, Some("[" | "test" | "command" | "type" | "which" | "hash"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(script: &str) -> (Vec<String>, Vec<String>) {
        let c = commands(script).unwrap();
        let none = BTreeSet::new();
        let (always, sometimes): (Vec<_>, Vec<_>) = c.external(&none).partition(|(_, always)| *always);
        let names = |v: Vec<(&str, bool)>| v.into_iter().map(|(n, _)| n.to_string()).collect();
        (names(always), names(sometimes))
    }

    #[track_caller]
    fn check(script: &str, always: &str, sometimes: &str) {
        let (a, s) = found(script);
        assert_eq!((a.join(" ").as_str(), s.join(" ").as_str()), (always, sometimes), "{script}");
    }

    #[test]
    fn plain_commands() {
        check("#!/bin/sh\n# rsync\necho 'curl x' | gawk 1 > out && xz out\n", "gawk xz", "");
        check("FOO=1 rsync -a \"$1\" /x\n/usr/bin/git pull\n./local\n/opt/x/tool\n$EDITOR x\n", "git rsync", "");
        check("die() { logger \"$@\"; exit 1; }\ndie now", "logger", "");
        check("while read -r l; do bc <<< \"$l\"; done < <(jq . f)", "bc jq", "");
    }

    #[test]
    fn conditions() {
        check("if git diff; then curl x; else wget x; fi", "git", "curl wget");
        check("case $1 in a) tar x;; esac", "", "tar");
        check("command -v pigz > /dev/null && pigz x\n[ -x /bin/lsof ] && lsof", "", "lsof pigz");
        check("curl x || wget x\ncurl y && tar x", "curl tar", "wget");
        check("if [ x ]; then jq; fi; jq", "jq", "");
    }

    #[test]
    fn nested_commands() {
        check("x=$(curl \"$(hostname)\")\ny=\"a `perl -e 1` b\"", "curl hostname perl", "");
        check("cat <<E\n$(jq .)\nE\ncat <<'E'\n$(curl)\nE\n", "jq", "");
        check("${PAGER:-$(tput x)}\necho $(( $(bc) + 1 ))", "bc", "tput");
        check("find . -name x -exec file {} \\; | xargs -0 -n 1 zstd -d", "file find xargs zstd", "");
        check("sudo -u root env A=1 rsync\nexec timeout -k 5 10s ssh x\nnice -n 5 make", "make rsync ssh sudo", "");
        check("sh -c 'ip addr | column -t'\ntrap 'tput reset' EXIT", "column ip tput", "");
    }

    #[test]
    fn functions_run_when_called() {
        let show = "qr() { qrencode; }\nshow() { gpg -d; if x; then qr; fi; }\nhelp() { man x; help; }\n";
        check(&format!("{show}case $1 in show) show;; esac"), "gpg man x", "qrencode");
        check(&format!("{show}qr"), "gpg man qrencode x", "");
        check("a() { b; }\nb() { curl; }\na", "curl", "");
    }

    #[test]
    fn commands_in_variables() {
        check("GPG=\"gpg\"; which gpg2 > /dev/null && GPG=gpg2\nrun() { $GPG -d; }", "gpg which", "gpg2");
        check("export TAR='tar -x'\n\"${TAR}\" f; X=$(pwd); $X; $Y", "tar", "");
    }

    #[test]
    fn functions_of_other_files_are_not_commands() {
        let c = commands("helper x\ncurl").unwrap();
        let helpers = BTreeSet::from(["helper".to_string()]);
        let names: Vec<&str> = c.external(&helpers).map(|(n, _)| n).collect();
        assert_eq!(names, ["curl"]);
        assert!(commands("if then fi (").is_err());
    }
}
