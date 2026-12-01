"""A small, conservative reader of Bash command lines for `guard.py` (KINIG-110, KINIG-141).

It is not a shell parser. It finds the simple commands of a line well enough to check their programs, arguments and
redirects; what it cannot see (`eval`, a script piped into `sh`, variables) is left to the snapshot check after the
command (`snapshot.py`).
"""

import os
import re

PREFIX_WORDS = ("sudo", "time", "command", "exec", "env", "nohup", "builtin")
# A redirect operator at the start of a word, with an optional descriptor (`2`, `{fd}`): `>`, `>>`, `&>`, `&>>`, `>&`,
# `>|`, `<`, `<&`, `<>`. Not a heredoc or here-string (`<<`, `<<<`). The Bash tool runs zsh, where a descriptor has one
# digit (`12>f` passes `12` as an argument, and a container ID may be all digits) and `<->`, `<1-9>` are globs.
REDIRECT_RE = re.compile(r"^(?:\d|\{\w+\})?(?:&>>?|>>?[&|]?|<>|<&|<(?![<\d-]))")
# Write or read-write redirect operators checked by Rule 8 (`redirect_targets`). Includes multi-digit descriptors (`10>f`).
# `>&` must come before `>>?` so `>&file` parses with op `>&`, not op `>` and target `&file`.
WRITE_REDIRECT_RE = re.compile(r"^(?:\d+|\{\w+\})?(&>>?|>&|>>?\|?|<>)(.*)$")
# Non-descriptor text glued directly before a write/rw redirect (`x>crates/x.rs`, `x>&crates/x.rs`, `x<>crates/x.rs`).
GLUED_REDIRECT_RE = re.compile(r"^([^\s<>|&;{}]*[^0-9\s<>|&;{}])(&>>?|>&|>>?\|?|<>)(.*)$")


def skeleton(command):
    """The command without heredoc bodies and comments, and its quoted strings.

    A quoted string becomes its text when it is one word (a path, a sed script), otherwise a `QSTRn` placeholder whose
    text is in the returned dict (for `bash -c`). Commit messages and PR bodies are quoted or heredocs, so an arrow or a
    path inside them is never read as a redirect.
    """
    text = re.sub(r"<<-?\s*\\?(['\"]?)(\w[\w-]*)\1([^\n]*)\n.*?\n\s*\2[ \t]*(?=\n|$)", r"<< \3", command, flags=re.S)
    out, bodies, i = [], {}, 0
    while i < len(text):
        c = text[i]
        if c in "'\"":
            j = text.find(c, i + 1)
            while c == '"' and j > 0 and text[j - 1] == "\\":
                j = text.find(c, j + 1)
            if j < 0:
                j = len(text)
            body = text[i + 1:j]
            # A one-word body goes back as text (a path, a sed script); one with shell metacharacters stays opaque, so
            # `python3 -c 'print(open("x").read())'` is not read as a command `open`.
            if body and not re.search(r"[\s()|;&<>`]", body):
                out.append(body)
            else:
                key = "QSTR{}".format(len(bodies))
                bodies[key] = body
                out.append(key)
            i = j + 1
            continue
        if c == "#" and (i == 0 or text[i - 1] in " \t\n;&|("):
            j = text.find("\n", i)
            i = len(text) if j < 0 else j
            continue
        out.append(c)
        i += 1
    return "".join(out), bodies


def _find_matching_paren(text, open_idx):
    """Index of the `)` matching `(` at `open_idx`, or `len(text)` if unclosed."""
    depth, i = 1, open_idx + 1
    while i < len(text) and depth > 0:
        if text[i] == "(":
            depth += 1
        elif text[i] == ")":
            depth -= 1
            if depth == 0:
                return i
        i += 1
    return len(text)


def _tokenize(part):
    """Split a simple-command slice into words, separating glued write redirects (`x>file` -> `x`, `>file`)."""
    words = []
    for tok in re.findall(r"\d?&?>>?\S*|<<|\S+", part):
        m = GLUED_REDIRECT_RE.match(tok)
        if m:
            words.append(m.group(1))
            words.append(m.group(2) + m.group(3))
        else:
            words.append(tok)
    return words


def parse_segments(skel):
    """Parse `skel` into `(segments, feeders, cuts)` without losing words after `$(...)` or backticks (KINIG-141).

    - Splits simple commands on `&&`, `||`, `;`, `|`, standalone background `&` (and zsh `&!`), `(`, `)`, and newlines.
    - Extracts command substitutions `$(...)` and `` `...` `` (and process substitutions `<(...)`, `>(...)`) as nested
      segments while keeping words after the closing delimiter inside the outer command.
    - `feeders[i]` holds the indices of segments feeding command `i` (all its command substitutions, plus a piped-in command).
    - `cuts[i]` is True when command `i` contained a command substitution (so trailing variable assignments are not trusted).
    """
    text = skel.replace(">|", "> ")  # the clobber redirect is a redirect, not a pipe
    segs, feeds, cuts = [], [], []

    def emit(buf, sub_inners, proc_inners, piped_from, had_sub):
        words = _tokenize("".join(buf))
        idx = len(segs)
        segs.append(words)
        my_feeds = [piped_from] if piped_from is not None else []
        feeds.append(my_feeds)
        cuts.append(had_sub)
        for inner in sub_inners:
            sub_start = len(segs)
            scan(inner)
            for j in range(sub_start, len(segs)):
                if segs[j]:
                    my_feeds.append(j)
        for inner in proc_inners:
            scan(inner)
        return idx

    def scan(src):
        buf, sub_inners, proc_inners = [], [], []
        piped_from, had_sub, i, n = None, False, 0, len(src)
        while i < n:
            ch = src[i]
            nxt = src[i + 1] if i + 1 < n else ""
            prev = src[i - 1] if i > 0 else ""
            if ch == "$" and nxt == "(":
                end = _find_matching_paren(src, i + 1)
                sub_inners.append(src[i + 2:end])
                had_sub = True
                buf.append(" ")
                i = end + 1
                continue
            if ch in "<>" and nxt == "(":
                end = _find_matching_paren(src, i + 1)
                proc_inners.append(src[i + 2:end])
                # Keep a non-redirect placeholder so `without_redirects` never eats the word after `<(...)` / `>(...)`.
                buf.append(" " + ch + "() ")
                i = end + 1
                continue
            if ch == "`":
                end = src.find("`", i + 1)
                if end < 0:
                    end = n
                sub_inners.append(src[i + 1:end])
                had_sub = True
                buf.append(" ")
                i = end + 1
                continue
            if (ch == "&" and nxt == "&") or (ch == "|" and nxt == "|"):
                emit(buf, sub_inners, proc_inners, piped_from, had_sub)
                buf, sub_inners, proc_inners, piped_from, had_sub = [], [], [], None, False
                i += 2
                continue
            if ch == "|":
                idx = emit(buf, sub_inners, proc_inners, piped_from, had_sub)
                buf, sub_inners, proc_inners, piped_from, had_sub = [], [], [], idx, False
                i += 1
                continue
            # Standalone background `&` (or zsh `&!`), never `&>` / `>&` / `<&`.
            if ch == "&" and prev not in "<>" and nxt not in "&>":
                emit(buf, sub_inners, proc_inners, piped_from, had_sub)
                buf, sub_inners, proc_inners, piped_from, had_sub = [], [], [], None, False
                i += 2 if nxt == "!" else 1
                continue
            if ch in ";\n()":
                emit(buf, sub_inners, proc_inners, piped_from, had_sub)
                buf, sub_inners, proc_inners, piped_from, had_sub = [], [], [], None, False
                i += 1
                continue
            buf.append(ch)
            i += 1
        emit(buf, sub_inners, proc_inners, piped_from, had_sub)

    scan(text)
    return segs, feeds, cuts


def segments(skel):
    """The raw words of each simple command."""
    return parse_segments(skel)[0]


def feeders(skel):
    """For each command of `segments(skel)`, the indexes of the commands whose output becomes its arguments."""
    return parse_segments(skel)[1]


def command_words(words):
    """The words from the program on: leading `VAR=value` assignments and prefixes like `sudo` dropped, and the
    command that `xargs`, `find -exec`, `nice` or `timeout` run unwrapped, so `xargs sed -i` reads as `sed -i`."""
    while words and (re.match(r"^[A-Za-z_][A-Za-z0-9_]*=", words[0]) or words[0].lstrip("\\") in PREFIX_WORDS):
        words = words[1:]
    if words and words[0].startswith("\\"):
        words = [words[0].lstrip("\\")] + words[1:]
    while words:
        name = os.path.basename(words[0])
        if name in ("xargs", "nice", "timeout", "caffeinate"):
            rest, i = words[1:], 0
            while i < len(rest) and (rest[i].startswith("-") or (name == "timeout" and i == 0)):
                i += 2 if rest[i] in ("-n", "-I", "-L", "-P", "-d", "-s", "-E") else 1
            words = rest[i:]
        elif name == "find" and ("-exec" in words or "-execdir" in words):
            key = "-exec" if "-exec" in words else "-execdir"
            words = [w for w in words[words.index(key) + 1:] if w not in (";", "\\;", "+", "{}")]
        else:
            return words
    return words


def remember_assignments(raw, bodies, env, cut=False):
    """Records `NAME=value` segments (and `export NAME=value`) in `env`, so a later `git -C "$NAME"` or `cd "$NAME"`
    in the same line is judged by the directory it names. Assignments that prefix a command change only its
    environment, so they are not recorded. A value this reader cannot know (`R=$(…)`, which the segment split leaves
    as `R=`, or one built from another substitution) makes the variable unknown, not empty. `cut` says a
    substitution appeared in the segment, so its last value (`R=x` of `R=x$(…)`) is incomplete."""
    words = raw[1:] if raw[:1] == ["export"] else raw
    if not words or not all(re.match(r"^[A-Za-z_][A-Za-z0-9_]*=", w) for w in words):
        return
    for w in words:
        key, value = w.split("=", 1)
        value = expand(bodies.get(value, value), env)
        if not value or "$" in value or "`" in value or (cut and w is words[-1]):
            env.pop(key, None)
        else:
            env[key] = value


def expand(word, env):
    """`word` with `$NAME` and `${NAME}` replaced for the variables the line itself assigned; others stay."""
    if "$" not in word or not env:
        return word
    return re.sub(r"\$\{?([A-Za-z_][A-Za-z0-9_]*)\}?", lambda m: env.get(m.group(1), m.group(0)), word)


def redirect_targets(words):
    """File paths written by shell redirects (`>`, `>>`, `>|`, `&>`, `&>>`, `>&`, `<>`, with optional fd)."""
    out = []
    for i, w in enumerate(words):
        m = WRITE_REDIRECT_RE.match(w)
        if not m:
            continue
        op, rest = m.group(1), m.group(2)
        target = rest or (words[i + 1] if i + 1 < len(words) else "")
        if not target or target == "/dev/null":
            continue
        if op == ">&" and re.fullmatch(r"\d+|-", target):
            continue
        if op in (">", ">>", ">|") and target.startswith("&"):
            continue
        out.append(target)
    return out


def without_redirects(words):
    """`words` without the redirects (`>f`, `2>&1`, `&>f`, `>>f`, `<f`, `>&f`, `<&0`, `<>f`, `10>f`, `{fd}>f`) and the
    word after a bare operator (`> f`), so a check that reads a command's arguments does not take a redirect for one.
    `redirect_targets` reads them from the full words. A heredoc `<<` is kept: `is_inline_script` looks for it. So is
    a bare operator that ends its segment (`> $(…)`, `<(…)`), which checks read as an unknown argument."""
    out, i = [], 0
    while i < len(words):
        m = REDIRECT_RE.match(words[i])
        if not m or (m.end() == len(words[i]) and i + 1 == len(words)):
            out.append(words[i])
        elif m.end() == len(words[i]):
            i += 1
        i += 1
    return out


def tee_targets(name, args):
    return [a for a in args if not a.startswith("-")] if name == "tee" else []


def git_subcommand(args, workdir):
    """(subcommand, its arguments, the repository directory) of `git <args>`, following `-C`."""
    repo, i = workdir, 0
    while i < len(args) and args[i].startswith("-"):
        if args[i] == "-C" and i + 1 < len(args):
            repo = os.path.normpath(os.path.join(repo, os.path.expanduser(args[i + 1])))
            i += 2
        elif args[i] in ("-c", "--git-dir", "--work-tree", "--namespace") and i + 1 < len(args):
            i += 2
        else:
            i += 1
    if i >= len(args):
        return "", [], repo
    return args[i], args[i + 1:], repo
