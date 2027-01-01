# 1Password Reference Parsing Design

## Decision and implementation

Claudius implements **Option 1** in [the secret resolver](../src/secrets.rs).
With [1Password configured](../README.md#secret-management), it processes
`{{op://...}}` references first, then bare references for compatibility.
Use delimiters for references embedded in a URL or other text. Quote shell
values containing spaces or special characters.

A bare reference has no explicit end. In
`https://api.example.com/op://vault/item/field/path`, the final segment could
belong to the reference or the URL. The fallback parser uses heuristics and
warns about ambiguous URL references. No removal date is set for bare references.

## Alternatives considered

### Option 1: Explicit Delimiters (Recommended)

Use a template syntax to make boundaries explicit:

```bash
export CLAUDIUS_SECRET_BASE_URL='https://api.example.com/{{op://vault/API Access/Account ID}}/v1'
```

Advantages:

- Clear, unambiguous boundaries
- Supports spaces and multiple references in one value
- Preserves surrounding URL path segments

### Option 2: URL Encoding

Require URL encoding for op:// references in URLs:

```bash
ANTHROPIC_BASE_URL=https://gateway.ai.cloudflare.com/v1/op%3A%2F%2FPrivate%2FCLOUDFLARE%20AI%20Gateway%2FAccount%20ID/op%3A%2F%2FPrivate%2FCLOUDFLARE%20AI%20Gateway%2FGateway%20ID/anthropic
```

Advantages:

- Standard URL encoding
- No ambiguity with URL paths

Disadvantages:

- Hard to read and write
- Easy to make mistakes

### Option 3: Structured Format

Define a strict format for op:// references:

```text
op://<vault>/<item>/<field>
op://<vault>/<item>/<section>/<field>
```

And require escaping of forward slashes in names:

```bash
# If item name contains "/", escape it as "\/"
op://Private/CLOUDFLARE AI Gateway\/Production/Account ID
```

Advantages:

- Predictable structure
- Can parse deterministically

Disadvantages:

- Requires users to escape special characters
- Still ambiguous when embedded in URLs

### Option 4: Reference Resolution Pass

Keep op:// references separate and use variable substitution:

```bash
export CLAUDIUS_SECRET_ACCOUNT_ID='op://vault/API Access/Account ID'
export CLAUDIUS_SECRET_BASE_URL='https://api.example.com/$CLAUDIUS_SECRET_ACCOUNT_ID/v1'
```

Advantages:

- No parsing ambiguity
- Leverages existing variable expansion
- More maintainable

Disadvantages:

- Requires two-step definition
- More verbose

## Examples

```bash
# Simple reference (backward compatible)
export CLAUDIUS_SECRET_API_KEY='op://vault/item/api-key'

# URL with references
export CLAUDIUS_SECRET_BASE_URL='https://api.example.com/v1/{{op://vault/account/id}}/{{op://vault/account/region}}/endpoint'

# Mixed content
export CLAUDIUS_SECRET_AUTH_HEADER='Bearer {{op://vault/API Tokens/Service Token}}'

# Multiple references
export CLAUDIUS_SECRET_ENDPOINT='{{op://vault/service/host}}:{{op://vault/service/port}}'
```
