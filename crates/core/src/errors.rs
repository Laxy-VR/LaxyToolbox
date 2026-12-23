//! ffmpeg and yt-dlp fail in riddles. This turns the ones we have seen into a
//! sentence somebody can act on.

/// Lowercase phrases to look for, most specific first, and what to say.
const HINTS: &[(&[&str], &str)] = &[
    (
        &["no space left", "not enough space", "disk full"],
        "Your disk is full. Free up some space and try again.",
    ),
    (
        &["permission denied", "error opening output", "could not open file"],
        "Could not save the file. Close it if it is open in a player, or choose a different \
         output folder.",
    ),
    (
        // The subtitles filter says this, so it is about an input.
        &["unable to open"],
        "The subtitle file could not be opened. Check it still exists and is a valid .srt, .ass, \
         or .vtt file.",
    ),
    (
        &[
            "moov atom not found",
            "invalid data found",
            "could not find codec parameters",
            "error while decoding",
            "header missing",
        ],
        "The source file looks incomplete or damaged. Try playing it first to check it works.",
    ),
    (
        &["no such file", "does not exist"],
        "The source file was moved or deleted before it could be processed.",
    ),
    (&["divisible by 2"], "That video has an unusual size. Try a different resolution setting."),
    (
        &["invalid too big or non positive size"],
        "The crop does not fit this video's picture. Redraw the crop box, or pick No crop.",
    ),
    (
        &["required nvenc api version"],
        "Your NVIDIA driver is too old for GPU encoding. Update it, or set Hardware to CPU.",
    ),
    (
        &[
            "cannot load nvcuda",
            "openencodesessionex",
            "no capable devices",
            "initializeencoder failed",
            "nvenc",
            "createcomponent",
            "_amf",
            "mfx session",
            "_qsv",
        ],
        "Your graphics card could not handle this encode. Set Hardware to CPU and try again.",
    ),
    (
        &[
            "getaddrinfo",
            "failed to resolve",
            "failed to lookup address",
            "name resolution",
            "unable to download webpage",
            "network is unreachable",
            "temporary failure",
            "urlopen error",
            "timed out",
            "timeout:",
        ],
        "No internet connection, or the site did not respond. Check your connection and try again.",
    ),
    (&["private video", "this video is private"], "That video is private, so it cannot be downloaded."),
    (
        &[
            "video unavailable",
            "video is unavailable",
            "no longer available",
            "removed by the user",
            "account associated with this video has been terminated",
        ],
        "That video is no longer available.",
    ),
    (
        &["confirm your age", "age restricted", "age-restricted", "inappropriate for some users"],
        "That video is age restricted. Pick a browser under Cookies to use your signed in session.",
    ),
    (
        &["members-only", "members only", "join this channel", "available to music premium"],
        "That video is for members only, so it cannot be downloaded.",
    ),
    (
        &["requested format is not available", "requested format not available"],
        "The quality you asked for is not offered for this video. Try Best available under the \
         resolution menu.",
    ),
    (
        &["http error 429", "too many requests"],
        "The site is limiting downloads right now. Wait a while and try again.",
    ),
    (
        &["http error 403", "forbidden"],
        "The site refused the download. Pick a browser under Cookies to use your signed in session.",
    ),
    (
        &["this live event will begin", "premieres in", "live event will begin", "not started"],
        "That video is a scheduled stream that has not started yet.",
    ),
    (&["unsupported url"], "That link is not from a site the downloader supports."),
    (
        &["not a valid url"],
        "That does not look like a valid link. Check you copied the whole URL.",
    ),
    (
        &["unable to extract", "unable to find"],
        "The site changed and the downloader could not read it. Try again later, or use a \
         different link.",
    ),
];

/// How ffmpeg ends every failure, whatever went wrong.
const GENERIC: &[&str] = &[
    "conversion failed",
    "nothing was written into output",
    "task finished with error code",
    "terminating thread with return code",
    "error while filtering",
    "error reinitializing filters",
    "failed to configure",
    "exiting normally",
];

pub fn explain(log: &[String]) -> String {
    let all = log.join("\n").to_lowercase();
    if let Some((_, hint)) = HINTS.iter().find(|(phrases, _)| phrases.iter().any(|p| all.contains(p))) {
        return (*hint).into();
    }
    // Nothing we know: the last line that says something.
    let lines = || log.iter().map(|l| without_prefix(l)).filter(|l| !l.is_empty());
    let telling = lines().rfind(|line| {
        let lower = line.to_lowercase();
        !is_progress(line) && !GENERIC.iter().any(|g| lower.starts_with(g))
    });
    telling.or(lines().next_back()).unwrap_or("Something went wrong.").to_owned()
}

/// ffmpeg's -progress output, such as "frame=120".
fn is_progress(line: &str) -> bool {
    line.split_once('=').is_some_and(|(key, value)| {
        !value.contains(char::is_whitespace)
            && key.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    })
}

/// Without "ERROR:" and "[youtube] ".
fn without_prefix(line: &str) -> &str {
    let line = line.trim();
    let line = line.strip_prefix("ERROR:").unwrap_or(line).trim();
    match line.split_once("] ") {
        Some((tag, rest)) if tag.starts_with('[') => rest.trim(),
        _ => line,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn explained(log: &[&str]) -> String {
        explain(&log.iter().map(|l| (*l).to_owned()).collect::<Vec<_>>())
    }

    #[test]
    fn known_problems_get_advice_and_unknown_ones_their_own_words() {
        assert!(explained(&["x", "[mov] moov atom not found", "Conversion failed!"]).contains("damaged"));
        assert!(explained(&["ERROR: [youtube] abc: Private video"]).contains("private"));
        assert_eq!(
            explained(&["[scale @ 0x5] Odd thing happened", "frame=0", "Conversion failed!"]),
            "Odd thing happened"
        );
        assert_eq!(explained(&[]), "Something went wrong.");
        assert_eq!(explained(&["Conversion failed!"]), "Conversion failed!");
    }
}
