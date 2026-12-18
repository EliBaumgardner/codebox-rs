//! A repository's instruction files reach the model in the agent's system prompt.

mod kernel_support;

use kernel_support::*;

/// The section a request's system prompt holds for the repository's instructions, when it has one.
fn directives(kernel: &Kernel, index: usize) -> Option<String> {
    let prompt = system(kernel, index);
    let start = prompt.find("<project_directives>")?;
    let end = prompt.find("</project_directives>")?;
    Some(prompt[start..end].to_string())
}

#[test]
fn a_repositorys_instruction_files_are_in_the_system_prompt() {
    let dir = plain_project();
    fs::write(dir.join("CLAUDE.md"), "Answer in French.\n").unwrap();
    fs::write(dir.join("AGENTS.md"), "Run the tests before reporting.\n").unwrap();
    let mut kernel = Kernel::new(&dir, read_policy(&dir), None, vec![say("done")]);

    kernel.turn("what is here?");

    let section =
        directives(&kernel, 0).expect("the system prompt has the repository's instructions");
    assert!(
        section.contains(&format!("the repository at {}", dir.display())),
        "{section}"
    );
    assert!(
        section.contains("=== CLAUDE.md ===\nAnswer in French.\n"),
        "{section}"
    );
    assert!(
        section.contains("=== AGENTS.md ===\nRun the tests before reporting."),
        "{section}"
    );
}

#[test]
fn a_repository_with_no_instruction_file_adds_nothing_to_the_system_prompt() {
    let dir = plain_project();
    let mut kernel = Kernel::new(&dir, read_policy(&dir), None, vec![say("done")]);

    kernel.turn("what is here?");

    assert_eq!(directives(&kernel, 0), None, "{}", system(&kernel, 0));
}

#[test]
fn an_agent_that_moves_is_given_the_instructions_of_the_repository_it_moved_to() {
    let (first, second, bare) = (plain_project(), plain_project(), plain_project());
    fs::write(first.join("CLAUDE.md"), "Rule of the first repository.\n").unwrap();
    fs::write(second.join("AGENTS.md"), "Rule of the second repository.\n").unwrap();
    let moves = vec![
        call(
            "m1",
            "change_directory",
            json!({"path": second.display().to_string()}),
        ),
        call(
            "m2",
            "change_directory",
            json!({"path": bare.display().to_string()}),
        ),
        say("moved twice"),
    ];
    let mut kernel = Kernel::new(&first, read_policy(&first), None, moves);

    kernel.turn("move to the second workspace, then to the bare one");

    assert!(
        directives(&kernel, 0)
            .unwrap()
            .contains("Rule of the first repository.")
    );
    let after_first_move = directives(&kernel, 1).expect("the second repository has instructions");
    assert!(
        after_first_move.contains("Rule of the second repository.")
            && !after_first_move.contains("Rule of the first repository."),
        "{after_first_move}"
    );
    assert_eq!(
        directives(&kernel, 2),
        None,
        "a repository with no instruction file leaves none: {}",
        system(&kernel, 2)
    );
}
