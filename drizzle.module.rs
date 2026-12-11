use nest_core::{
    hooks::NativeLifecycle,
    injector::instance_wrapper::InjectionToken,
    interfaces::module_definition_interface::{ModuleDefinition, ModuleMetadata, NativeProvider},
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
    InjectionToken::named(format!("Drizzle:{}", name.unwrap_or("default")))
}

#[derive(Default)]
pub struct DrizzleModule;

impl DrizzleModule {
    pub fn for_root(name: Option<&str>, database: DrizzleDatabase) -> ModuleDefinition {
        let token = get_drizzle_token(name);
        let provider = NativeProvider::value(token.clone(), "DrizzleDatabase", Arc::new(database))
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
        module.providers.push(provider);
        module.exports.push(token);
        ModuleDefinition::dynamic_module(module)
    }
}
