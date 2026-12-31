// Only harness-authored messages may reach the console. Filesystem, child
// process and browser exceptions can contain local paths, URLs or arguments.
export class FixtureError extends Error {}

export async function runFixture(task) {
  try {
    await task();
  } catch (error) {
    console.error(error instanceof FixtureError ? error.message :
      "Fixture failed. Check the input paths, build, temporary folder and child processes.");
    process.exitCode = 1;
  }
}
