use nest_core::{
    hooks::NativeLifecycle,
    injector::{
        instance_wrapper::{DependencySpec, InjectionToken, Instance, NativeConstructor, Provider},
        module::ProviderRegistration,
    },
    interfaces::module_definition_interface::{
        AsyncModuleOptions, ModuleDefinition, ModuleMetadata, NativeProvider,
    },
};
use nest_store_kit::{MySqlExecutor, MySqlStoreSchema, PgExecutor, StoreSchema, sqlx};
use std::sync::Arc;

#[derive(Clone)]
pub enum DrizzleDatabase {
    Postgres(PgExecutor),
    MySql(MySqlExecutor),
}

impl DrizzleDatabase {
    pub async fn postgres(url: &str, connections: u32) -> Result<Self, sqlx::Error> {
        PgExecutor::connect(url, connections)
            .await
            .map(Self::Postgres)
    }

    pub async fn mysql(url: &str, connections: u32) -> Result<Self, sqlx::Error> {
        MySqlExecutor::connect(url, connections)
            .await
            .map(Self::MySql)
    }

    pub async fn migrate_postgres(&self, schema: &StoreSchema) -> Result<Vec<i32>, String> {
        let Self::Postgres(database) = self else {
            return Err("expected a PostgreSQL connection".into());
        };
        schema
            .migrate(database)
            .await
            .map_err(|error| error.to_string())
    }

    pub async fn migrate_mysql(&self, schema: &MySqlStoreSchema) -> Result<Vec<i32>, String> {
        let Self::MySql(database) = self else {
            return Err("expected a MySQL connection".into());
        };
        schema
            .migrate(database)
            .await
            .map_err(|error| error.to_string())
    }
}

pub fn get_drizzle_token(name: Option<&str>) -> InjectionToken {
    InjectionToken::named(match name.unwrap_or("default") {
        "default" => "DrizzleDatabase".to_owned(),
        name => format!("{name}DrizzleDatabase"),
    })
}

#[allow(non_snake_case)]
pub fn InjectDrizzle(name: Option<&str>) -> nest_core::common::OptionalFactoryDependency {
    nest_core::common::Inject(get_drizzle_token(name))
}

#[derive(Clone)]
pub enum DrizzleOptions {
    Database(DrizzleDatabase),
    Postgres { url: String, connections: u32 },
    MySql { url: String, connections: u32 },
}

impl DrizzleOptions {
    async fn connect(&self) -> Result<DrizzleDatabase, String> {
        match self {
            Self::Database(database) => Ok(database.clone()),
            Self::Postgres { url, connections } => DrizzleDatabase::postgres(url, *connections)
                .await
                .map_err(|error| error.to_string()),
            Self::MySql { url, connections } => DrizzleDatabase::mysql(url, *connections)
                .await
                .map_err(|error| error.to_string()),
        }
    }
}

#[derive(Default)]
pub struct DrizzleModule;

impl DrizzleModule {
    pub fn for_root(name: Option<&str>, database: DrizzleDatabase) -> ModuleDefinition {
        Self::forRoot(name, DrizzleOptions::Database(database))
    }

    #[allow(non_snake_case)]
    pub fn forRoot(name: Option<&str>, options: DrizzleOptions) -> ModuleDefinition {
        let mut module = Self::metadata(name);
        module.providers.push(NativeProvider::value(
            InjectionToken::of::<DrizzleOptions>(),
            "DrizzleOptions",
            Arc::new(options),
        ));
        ModuleDefinition::dynamic_module(module)
    }

    #[allow(non_snake_case)]
    pub fn forRootAsync(options: AsyncModuleOptions<DrizzleOptions>) -> ModuleDefinition {
        Self::forRootAsyncNamed(None, options)
    }

    #[allow(non_snake_case)]
    pub fn forRootAsyncNamed(
        name: Option<&str>,
        options: AsyncModuleOptions<DrizzleOptions>,
    ) -> ModuleDefinition {
        Self::metadata(name).registerAsync(InjectionToken::of::<DrizzleOptions>(), options)
    }

    fn metadata(name: Option<&str>) -> ModuleMetadata {
        let token = get_drizzle_token(name);
        let options = InjectionToken::of::<DrizzleOptions>();
        let provider = NativeProvider::new(ProviderRegistration::custom(
            token.clone(),
            "DrizzleDatabase",
            Provider::Factory {
                inject: vec![options.clone()],
            },
        ))
        .with_constructor(NativeConstructor {
            dependencies: vec![DependencySpec::required(options)],
            properties: vec![],
            factory: Arc::new(|args| {
                Box::pin(async move {
                    let options = args
                        .into_iter()
                        .next()
                        .flatten()
                        .ok_or("missing Drizzle options")?
                        .downcast::<DrizzleOptions>()
                        .map_err(|_| "invalid Drizzle options")?;
                    Ok(Arc::new(options.connect().await?) as Instance)
                })
            }),
        })
        .with_lifecycle(NativeLifecycle {
            onApplicationShutdown: Some(Arc::new(|value, _| {
                Box::pin(async move {
                    let database = value
                        .downcast::<DrizzleDatabase>()
                        .map_err(|_| "invalid database provider")?;
                    match database.as_ref() {
                        DrizzleDatabase::Postgres(db) => db.pool().close().await,
                        DrizzleDatabase::MySql(db) => db.pool().close().await,
                    }
                    Ok(())
                })
            })),
            ..Default::default()
        });
        let mut module = ModuleMetadata::new::<Self>("DrizzleModule");
        module.global = true;
        // Existing applications can still resolve the former token.
        let legacy = InjectionToken::named(format!("Drizzle:{}", name.unwrap_or("default")));
        module.providers.extend([
            provider,
            NativeProvider::new(ProviderRegistration::custom(
                legacy.clone(),
                "DrizzleDatabase alias",
                Provider::Existing(token.clone()),
            )),
        ]);
        module.exports.extend([token, legacy]);
        module
    }
}
