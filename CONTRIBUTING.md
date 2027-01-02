# Contributing

This is a cross-team project, aiming to build solid foundations for Rust UI libraries of all sorts.
New contributions are extremely welcome!

The basic process is simple:

1. Pick an [issue](https://github.com/DioxusLabs/taffy/issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22), or [file a new one](https://github.com/DioxusLabs/taffy/issues/new).
2. Comment in the issue that you plan to tackle it, and the team will assign the task to you.
3. Submit a PR.
4. Respond to feedback from reviewers and make sure CI passes.

The PR review process is completely open:  help us by commenting on, testing and approving PRs.

If you'd like to help on a consistent basis or are interested in project management, create a Discussions post, and we'll be happy to hand out triage rights.

## The "just" task runner

Taffy uses a task runner called [just](https://github.com/casey/just) to run tasks. This can be installed by running `cargo install --locked just`. This is just necessary for the commands of the form `just ...` to work.
If you do you not want to install `just` then you can peak into the `justfile` in the root of this repo to see the equivalent cargo command, which will usually be of the form `cargo run -rp <package> ...`.

## Testing

### Running tests

Flexbox layouts are tested by validating that layouts written in this crate perform the same as in Chrome.
This is done by rendering an equivalent layout in HTML and then generating a Rust test case which asserts that the resulting layout is the same when run through our layout engine.

You can run these tests without setting up a webdriver environment. And if you are looking to add a test case then no manual setup is required either: the test generation script downloads a matching pair of [Chrome for Testing](https://developer.chrome.com/blog/chrome-for-testing) and ChromeDriver builds into the `.chrome-for-testing` directory in the root of the repo (using the `scripts/getchrome` crate) and uses those. The download only happens once per version: subsequent runs reuse the already downloaded build. You can also trigger the download on its own by running `just getchrome`.

You can re-generate all tests by running `just gentest`. You should not manually update the tests in `tests/generated`. Instead, fix the script in `scripts/gentest/` and re-generate them. This can happen after a refactor. It can be helpful to commit the updated tests in a dedicated commit so that they can be easier to ignore during review.

To add a new test case add another HTML file to `/test_fixtures` following the current tests as a template for new tests.

**Note: test fixtures (HTML files in the `text_fixtures` directory) that begin with an "x" are considered disabled, and the test generation script will not generate a test for them (and as the test generation script overwrites the entire directory when generating tests, this means that prefixing an existing test with an "x" and then running the test generation script will delete that test)**

### Blitz Web Platform Tests

The **Blitz WPT** check automatically runs the `css` and `svg` Web Platform Tests for each PR. It compares the PR head with its merge-base, using the same resolved Blitz commit and WPT revision for both runs. Only the local Taffy dependency changes; no companion Blitz pin PR is needed.

Results appear in the workflow summary and, after the reporting workflow completes, in a marked section of the PR description. The run artifacts contain compressed base/candidate reports and a `wpt-diff` artifact with the full diff and tested commit hashes. WPT failures are reported as differences, not as a failing CI check; build and runner errors do fail the check.

For API-breaking changes, push the necessary Blitz compatibility changes to a branch in `DioxusLabs/blitz`, then add a standalone line to the Taffy PR description:

```text
blitz-revision: <full 40-character Blitz commit SHA>
```

This selects the candidate Blitz commit only. The baseline still uses Blitz main, and the report explicitly flags that the comparison includes Blitz compatibility changes. A Blitz PR is not required just to obtain results.

Adding, changing or removing this field reruns WPT. Other description edits (including automated result updates) do not. Push the new Blitz commit and update the field whenever the compatibility branch changes; branch names and abbreviated SHAs are not accepted. Results from an older PR head or override are not published. Use **Re-run all jobs** in Actions to retry a run without changing the PR.

The testing workflow has read-only permissions and no deployment credentials. A separate trusted workflow updates only the verified PR's WPT results section. The reusable workflow and helper scripts are pinned to a Blitz commit in both workflow files; update these pins together when upgrading the CI tooling.

### Writing tests

1. All tests should be wrapped in a module called `tests` gated by the standard `test` feature flag, to ensure they are not compiled unless tests are being run.

    ```rs
    #[cfg(test)]
    mod tests {
        // Place tests here
    }
    ```

2. For unit-testing this should be placed in the same file as the code they are testing
    1. If files become extremely long (more than a couple thousand lines of code), tests should be split out into its own file under the same module

    ```rs
    // file: ./src/my_struct.rs
    struct MyStruct;

    impl MyStruct {
        fn some_method() { .. }
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn test_of_some_method() { .. }
    }
    ```

3. For integration tests this should be placed within the `./tests` folder

    ```rs
    // file: ./tests/my_integration_test.rs
    #[test]
    fn integration_test_one() { .. }
    #[test]
    fn integration_test_two() { .. }
    ```

4. Each test should have a clear intent
    1. It should be evident what is being tested (naming, code, comments)
    2. When this test fails, it should be easy to understand what went wrong
    3. Fixture-based tests (`#[rstest]`) can help improve clarity when many related scenarios need to be checked

## Benchmarking

Benchmarks build on the same infrastructure as testing, and actually benchmarks are automatically generated from test fixtures just like tests.
Run `just bench` to run benchmarks locally. To run head-to-head benchmarks with Yoga, run `just bench --features yoga`. The PanGUI benchmarks can also be run against Morphorm and Torin with `--features morphorm,torin`. You will need `libclang-dev` or the xcode commandline tools installed in order to run the yoga benchmarks.

The alternating-span grid stress benchmarks are disabled by default. Enable them with `just bench --bench grid --features grid-alternating-spans`.
