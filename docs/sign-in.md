# Sign-in for people who build VibeLens

None of this is needed to use VibeLens without an account or with a local one.

## GitHub

GitHub only lets registered apps offer a sign-in. Registering is free:

1. Open [GitHub's page for a new OAuth app](https://github.com/settings/applications/new).
2. Name it VibeLens. Use the repository's address for both addresses. The second one is never used.
3. Tick **Enable Device Flow** and register.
4. Copy the **Client ID**. It is public. Do not make a client secret, VibeLens does not need one.
5. Build with it:

```bash
VIBELENS_GITHUB_CLIENT_ID=your-client-id cargo build --release
```

For the builds GitHub makes, add it under **Settings → Secrets and variables → Actions → Variables** with the same name.

VibeLens asks GitHub only for your public name.

## Hugging Face

Hugging Face reads the app's details from [huggingface-app.json](huggingface-app.json), so nothing has to be registered. The address inside that file must be the file's own public address. If you copy the project, change it there and in `src/account.rs`, or build with `VIBELENS_HUGGINGFACE_CLIENT_ID`.
