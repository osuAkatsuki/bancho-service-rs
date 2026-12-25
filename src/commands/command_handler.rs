use crate::commands::from_args::FromCommandArgs;
use crate::commands::{CommandResponse, CommandResult};
use crate::common::context::Context;
use crate::common::error::{AppError, ServiceResult};
use crate::common::redis_pool::RedisPool;
use crate::models::privileges::Privileges;
use crate::models::sessions::Session;
use async_trait::async_trait;
use hashbrown::HashMap;
use sqlx::{MySql, Pool};

#[derive(Debug)]
pub struct CommandProperties {
    pub name: &'static str,
    /// Other names that players can type for the command
    pub aliases: &'static [&'static str],
    pub forward_message: bool,
    pub required_privileges: Option<Privileges>,
    pub read_privileges: Option<Privileges>,
}

#[async_trait]
pub trait Command: Send + Sync {
    type Args: FromCommandArgs;
    const PROPERTIES: CommandProperties;
    async fn handle<C: Context>(ctx: &C, session: &Session, args: Self::Args) -> CommandResult;
}

pub struct RegisteredCommand {
    pub properties: CommandProperties,
    handler: Box<dyn CommandHandlerProxy>,
}

pub type CommandRouterInstance = std::sync::LazyLock<CommandRouter>;
pub struct CommandRouter {
    pub commands: HashMap<&'static str, RegisteredCommand>,
}

#[async_trait]
pub trait CommandHandlerProxy: Send + Sync {
    async fn handle(
        &self,
        ctx: &dyn Context,
        session: &Session,
        args: Option<&str>,
    ) -> ServiceResult<Option<CommandResponse>>;
}

struct CommandContext {
    db: Pool<MySql>,
    redis: RedisPool,
}

impl CommandContext {
    pub fn from_ctx(ctx: &dyn Context) -> Self {
        Self {
            db: ctx.db_pool().clone(),
            redis: ctx.redis_pool().clone(),
        }
    }
}

impl Context for CommandContext {
    fn db_pool(&self) -> &Pool<MySql> {
        &self.db
    }

    fn redis_pool(&self) -> &RedisPool {
        &self.redis
    }
}

impl Default for CommandProperties {
    fn default() -> Self {
        CommandProperties {
            name: "",
            aliases: &[],
            forward_message: true,
            required_privileges: None,
            read_privileges: None,
        }
    }
}

#[async_trait]
impl<CMD: Command> CommandHandlerProxy for CMD {
    async fn handle(
        &self,
        ctx: &dyn Context,
        session: &Session,
        args: Option<&str>,
    ) -> ServiceResult<Option<CommandResponse>> {
        let ctx = CommandContext::from_ctx(ctx);
        let args = CMD::Args::from_args(args)?;
        let answer = CMD::handle(&ctx, session, args).await?;
        Ok(Some(CommandResponse {
            answer,
            properties: CMD::PROPERTIES,
        }))
    }
}

#[macro_export]
macro_rules! commands {
    (
        include = [$( $p:expr => $cc:expr ),* $(,)?],
        $($c:path),* $(,)?
    ) => {
        std::sync::LazyLock::new(|| {
            use $crate::commands::{Command, CommandRouter, RegisteredCommand};
            fn into_pair<B: 'static + Command>(c: B) -> (&'static str, RegisteredCommand) {
                (B::PROPERTIES.name, RegisteredCommand::new(c))
            }

            #[allow(unused_mut)]
            let mut router = CommandRouter::from([ $(into_pair($c)),* ]);
            $(router.nest($p, std::ops::Deref::deref(&$cc));)*
            router
        })
    };
    ($($c:path),* $(,)?) => {
        $crate::commands!(include=[], $($c),*)
    }
}

impl<const N: usize> From<[(&'static str, RegisteredCommand); N]> for CommandRouter {
    fn from(value: [(&'static str, RegisteredCommand); N]) -> Self {
        CommandRouter {
            commands: HashMap::from(value),
        }
    }
}

impl CommandRouter {
    pub fn new() -> Self {
        Self {
            commands: HashMap::new(),
        }
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            commands: HashMap::with_capacity(capacity),
        }
    }

    pub fn get(&self, cmd_name: &str) -> Option<&RegisteredCommand> {
        self.commands.get(cmd_name).or_else(|| {
            self.commands
                .values()
                .find(|command| command.properties.aliases.contains(&cmd_name))
        })
    }

    /// The command that the player most likely meant, out of those that they may use.
    fn closest_name(&self, session: &Session, typed: &str) -> Option<&'static str> {
        let usable = self
            .commands
            .iter()
            .filter(|(_, command)| command.is_allowed_for(session))
            .map(|(name, _)| *name);
        closest(typed, usable)
    }

    pub fn register<C: 'static + Command>(&mut self, cmd: C) {
        self.commands
            .insert(C::PROPERTIES.name, RegisteredCommand::new(cmd));
    }

    pub fn nest(&mut self, name: &'static str, router: &'static CommandRouter) {
        self.commands
            .insert(name, RegisteredCommand::group(name, router));
    }
}

#[async_trait]
impl CommandHandlerProxy for &CommandRouter {
    async fn handle(
        &self,
        ctx: &dyn Context,
        session: &Session,
        args: Option<&str>,
    ) -> ServiceResult<Option<CommandResponse>> {
        match args {
            Some(args) => {
                let mut parts = args.splitn(2, ' ');
                let cmd_name = match parts.next() {
                    Some(cmd_name) => cmd_name.to_lowercase(),
                    // No command, ignore
                    None => return Ok(None),
                };
                let args = parts.next();
                match self.get(&cmd_name) {
                    Some(command) => {
                        if !command.is_allowed_for(session) {
                            return Err(AppError::CommandsUnauthorized);
                        }
                        command.handler.handle(ctx, &session, args).await
                    }
                    None => match self.closest_name(session, &cmd_name) {
                        Some(name) => Ok(Some(CommandResponse {
                            answer: Some(format!(
                                "I don't know \"{cmd_name}\". Did you mean \"{name}\"?"
                            )),
                            properties: CommandProperties {
                                forward_message: false,
                                ..Default::default()
                            },
                        })),
                        None => Err(AppError::CommandsUnknownCommand),
                    },
                }
            }
            None => Ok(None),
        }
    }
}

/// The name that takes the fewest typos to become `typed`, if that's at most one for every three letters.
fn closest(typed: &str, names: impl Iterator<Item = &'static str>) -> Option<&'static str> {
    names
        .map(|name| (typos(typed, name), name))
        .filter(|(typos, name)| *typos <= name.len() / 3)
        .min()
        .map(|(_, name)| name)
}

/// How many letters have to be added, removed or replaced to turn one word into the other.
fn typos(from: &str, to: &str) -> usize {
    let to: Vec<char> = to.chars().collect();
    let mut previous: Vec<usize> = (0..=to.len()).collect();
    // Longer words are too far from every name
    for (i, letter) in from.chars().take(MAX_TYPED_LETTERS).enumerate() {
        let mut current = vec![i + 1];
        for (j, other) in to.iter().enumerate() {
            let replaced = previous[j] + usize::from(letter != *other);
            current.push(replaced.min(previous[j + 1] + 1).min(current[j] + 1));
        }
        previous = current;
    }
    previous[to.len()]
}

const MAX_TYPED_LETTERS: usize = 32;

impl RegisteredCommand {
    fn is_allowed_for(&self, session: &Session) -> bool {
        self.properties
            .required_privileges
            .is_none_or(|required| session.has_all_privileges(required))
    }

    pub fn new<C: 'static + Command>(cmd: C) -> Self {
        Self {
            properties: C::PROPERTIES,
            handler: Box::new(cmd),
        }
    }

    pub fn group<C: 'static + CommandHandlerProxy>(name: &'static str, cmd: C) -> Self {
        Self {
            properties: CommandProperties {
                name,
                aliases: &[],
                forward_message: true,
                required_privileges: None,
                read_privileges: None,
            },
            handler: Box::new(cmd),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::COMMAND_ROUTER;

    #[test]
    fn finds_commands_by_their_other_names() {
        for (typed, name) in [
            ("last", "last"),
            ("r", "last"),
            ("rs", "last"),
            ("recent", "last"),
            ("w", "with"),
            ("m", "mirror"),
        ] {
            let command = COMMAND_ROUTER.get(typed).unwrap();
            assert_eq!(command.properties.name, name, "{typed}");
        }
    }

    #[test]
    fn no_two_commands_share_a_name() {
        let commands = COMMAND_ROUTER.commands.values();
        let mut names: Vec<_> = commands
            .flat_map(|command| {
                [command.properties.name]
                    .into_iter()
                    .chain(command.properties.aliases.iter().copied())
            })
            .collect();
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count);
    }

    #[test]
    fn suggests_a_command_for_typos_only() {
        let suggestion = |typed| closest(typed, COMMAND_ROUTER.commands.keys().copied());
        for typed in ["mirro", "miror", "mirorr", "mirrir", "mmirror"] {
            assert_eq!(suggestion(typed), Some("mirror"), "{typed}");
        }
        assert_eq!(suggestion("lastr"), Some("last"));
        assert_eq!(suggestion("wiht"), None);
        for typed in ["", "!!", "?!?!?!?!", "faq", "cuddles", "ьшккщк"] {
            assert_eq!(suggestion(typed), None, "{typed}");
        }
        assert_eq!(suggestion(&"a".repeat(2000)), None);
    }
}
