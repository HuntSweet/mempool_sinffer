//! Mempool-only node that only provides transaction pool information.
//!
//! This node:
//! - Connects to BSC P2P network to receive transaction gossip
//! - Maintains an in-memory transaction pool (no state validation)
//! - Provides RPC endpoints: txpool_* and eth_subscribe pendingTransactions
//! - Does NOT sync blocks, validate state, or provide other blockchain data
//!
//! Run with:
//! ```sh
//! cargo run --release -p example-mempool-only-node -- --http --ws
//! ```

#![warn(unused_crate_dependencies)]

use alloy_primitives::{BlockHash, U256};
use clap::Parser;
use eyre::Result;
use reth_chainspec::{
    hardfork, BaseFeeParams, BaseFeeParamsKind, Chain, ChainHardforks,
    ChainSpec, EthereumHardfork, ForkCondition, Hardfork, Head, NamedChain,
};
use reth_ethereum::{
    network::{config::rng_secret_key, EthNetworkPrimitives, NetworkConfig, NetworkManager},
    pool::{
        blobstore::InMemoryBlobStore, test_utils::OkValidator, CoinbaseTipOrdering,
        EthPooledTransaction, Pool, TransactionListenerKind, TransactionPool,
    },
    provider::test_utils::NoopProvider,
};
use reth_network_peers::NodeRecord;
use reth_primitives::SealedHeader;
use reth_rpc::{
    EthApiBuilder,
};
use reth_rpc_builder::{
    RpcModuleBuilder, RpcServerConfig, TransportRpcModuleConfig,
};
use reth_rpc_server_types::RethRpcModule;
use reth_ethereum::tasks::TokioTaskExecutor;
use std::{net::SocketAddr, str::FromStr, sync::Arc};
use tracing::{info, warn};

hardfork!(
    /// BSC hardforks
    BscHardfork {
        Ramanujan, Niels, MirrorSync, Bruno, Euler, Nano, Moran, Gibbs, Planck,
        Luban, Plato, Hertz, HertzFix, Kepler, Feynman, FeynmanFix,
        Haber, HaberFix, Bohr, Pascal, Prague,
    }
);

impl BscHardfork {
    fn bsc_mainnet() -> ChainHardforks {
        ChainHardforks::new(vec![
            (EthereumHardfork::Frontier.boxed(), ForkCondition::Block(0)),
            (EthereumHardfork::Homestead.boxed(), ForkCondition::Block(0)),
            (EthereumHardfork::Tangerine.boxed(), ForkCondition::Block(0)),
            (EthereumHardfork::SpuriousDragon.boxed(), ForkCondition::Block(0)),
            (EthereumHardfork::Byzantium.boxed(), ForkCondition::Block(0)),
            (EthereumHardfork::Constantinople.boxed(), ForkCondition::Block(0)),
            (EthereumHardfork::Petersburg.boxed(), ForkCondition::Block(0)),
            (EthereumHardfork::Istanbul.boxed(), ForkCondition::Block(0)),
            (EthereumHardfork::MuirGlacier.boxed(), ForkCondition::Block(0)),
            (Self::Ramanujan.boxed(), ForkCondition::Block(0)),
            (Self::Niels.boxed(), ForkCondition::Block(0)),
            (Self::MirrorSync.boxed(), ForkCondition::Block(5184000)),
            (Self::Bruno.boxed(), ForkCondition::Block(13082000)),
            (Self::Euler.boxed(), ForkCondition::Block(18907621)),
            (Self::Nano.boxed(), ForkCondition::Block(21962149)),
            (Self::Moran.boxed(), ForkCondition::Block(22107423)),
            (Self::Gibbs.boxed(), ForkCondition::Block(23846001)),
            (Self::Planck.boxed(), ForkCondition::Block(27281024)),
            (Self::Luban.boxed(), ForkCondition::Block(29020050)),
            (Self::Plato.boxed(), ForkCondition::Block(30720096)),
            (EthereumHardfork::Berlin.boxed(), ForkCondition::Block(31302048)),
            (EthereumHardfork::London.boxed(), ForkCondition::Block(31302048)),
            (Self::Hertz.boxed(), ForkCondition::Block(31302048)),
            (Self::HertzFix.boxed(), ForkCondition::Block(34140700)),
            (EthereumHardfork::Shanghai.boxed(), ForkCondition::Timestamp(1705996800)),
            (Self::Kepler.boxed(), ForkCondition::Timestamp(1705996800)),
            (Self::Feynman.boxed(), ForkCondition::Timestamp(1713419340)),
            (Self::FeynmanFix.boxed(), ForkCondition::Timestamp(1713419340)),
            (EthereumHardfork::Cancun.boxed(), ForkCondition::Timestamp(1718863500)),
            (Self::Haber.boxed(), ForkCondition::Timestamp(1718863500)),
            (Self::HaberFix.boxed(), ForkCondition::Timestamp(1727316120)),
            (Self::Bohr.boxed(), ForkCondition::Timestamp(1727317200)),
            (Self::Pascal.boxed(), ForkCondition::Timestamp(1742436600)),
            (Self::Prague.boxed(), ForkCondition::Timestamp(1742436600)),
        ])
    }
}

fn bsc_chain_spec() -> Arc<ChainSpec> {
    // Simplified BSC chain spec - we don't need full genesis for mempool-only node
    let hardforks = BscHardfork::bsc_mainnet();
    ChainSpec {
        chain: Chain::from_named(NamedChain::BinanceSmartChain),
        genesis: Default::default(),
        paris_block_and_final_difficulty: Some((0, U256::from(0))),
        hardforks,
        deposit_contract: None,
        base_fee_params: BaseFeeParamsKind::Constant(BaseFeeParams::new(1, 1)),
        prune_delete_limit: 3500,
        genesis_header: SealedHeader::new(
            Default::default(),
            BlockHash::from_str(
                "0x0d21840abff46b96c84b2ac9e10e4f5cdaeb5693cb665db62a2f3b02d2d57b5b",
            )
            .unwrap(),
        ),
        ..Default::default()
    }
    .into()
}

/// BSC mainnet bootnodes
static BOOTNODES: [&str; 6] = [
    "enode://433c8bfdf53a3e2268ccb1b829e47f629793291cbddf0c76ae626da802f90532251fc558e2e0d10d6725e759088439bf1cd4714716b03a259a35d4b2e4acfa7f@52.69.102.73:30311",
    "enode://571bee8fb902a625942f10a770ccf727ae2ba1bab2a2b64e121594a99c9437317f6166a395670a00b7d93647eacafe598b6bbcef15b40b6d1a10243865a3e80f@35.73.84.120:30311",
    "enode://fac42fb0ba082b7d1eebded216db42161163d42e4f52c9e47716946d64468a62da4ba0b1cac0df5e8bf1e5284861d757339751c33d51dfef318be5168803d0b5@18.203.152.54:30311",
    "enode://3063d1c9e1b824cfbb7c7b6abafa34faec6bb4e7e06941d218d760acdd7963b274278c5c3e63914bd6d1b58504c59ec5522c56f883baceb8538674b92da48a96@34.250.32.100:30311",
    "enode://ad78c64a4ade83692488aa42e4c94084516e555d3f340d9802c2bf106a3df8868bc46eae083d2de4018f40e8d9a9952c32a0943cd68855a9bc9fd07aac982a6d@34.204.214.24:30311",
    "enode://5db798deb67df75d073f8e2953dad283148133acb520625ea804c9c4ad09a35f13592a762d8f89056248f3889f6dcc33490c145774ea4ff2966982294909b37a@107.20.191.97:30311",
];

fn boot_nodes() -> Vec<NodeRecord> {
    BOOTNODES.iter().filter_map(|s| s.parse().ok()).collect()
}

fn head() -> Head {
    Head { number: 40_000_000, timestamp: 1742436600, ..Default::default() }
}

#[derive(Parser, Debug)]
#[command(name = "mempool-only-node")]
#[command(about = "A mempool-only node that only provides transaction pool information")]
struct Args {
    /// Enable HTTP RPC server
    #[arg(long)]
    http: bool,

    /// Enable WebSocket RPC server
    #[arg(long)]
    ws: bool,

    /// HTTP RPC address
    #[arg(long, default_value = "127.0.0.1:8545")]
    http_addr: SocketAddr,

    /// WebSocket RPC address
    #[arg(long, default_value = "127.0.0.1:8546")]
    ws_addr: SocketAddr,

    /// P2P listen address
    #[arg(long, default_value = "0.0.0.0:30303")]
    p2p_addr: SocketAddr,
}

#[tokio::main]
async fn main() -> Result<()> {
    // Initialize tracing
    tracing_subscriber::fmt::init();

    let args = Args::parse();

    info!("Starting mempool-only node...");

    // Create a no-op provider (we don't need blockchain state)
    let chain_spec = bsc_chain_spec();
    let client = NoopProvider::eth(chain_spec.clone());

    // Create transaction pool with OkValidator (accepts all transactions without state validation)
    let pool: Pool<
        OkValidator<EthPooledTransaction>,
        CoinbaseTipOrdering<EthPooledTransaction>,
        InMemoryBlobStore,
    > = Pool::new(
        OkValidator::default().set_propagate_transactions(false), // Don't propagate, just receive
        CoinbaseTipOrdering::default(),
        InMemoryBlobStore::default(),
        Default::default(),
    );

    // Configure network
    let local_key = rng_secret_key();
    let bsc_boot_nodes = boot_nodes();
    let head = head();

    let net_cfg = NetworkConfig::<_, EthNetworkPrimitives>::builder(local_key)
        .boot_nodes(bsc_boot_nodes.clone())
        .set_head(head)
        .listener_addr(args.p2p_addr)
        .build(client.clone());

    let transactions_manager_config = net_cfg.transactions_manager_config.clone();

    // Create network manager with transaction pool
    let (_handle, network, txpool, _) = NetworkManager::builder(net_cfg)
        .await?
        .transactions(pool.clone(), transactions_manager_config)
        .split_with_handle();

    info!("Network configured, connecting to BSC peers...");
    info!("Node discovery enabled - will discover additional peers beyond bootnodes");

    // Spawn network and transaction pool tasks
    tokio::task::spawn(network);
    tokio::task::spawn(txpool);

    // Wait a bit for peers to connect
    tokio::time::sleep(tokio::time::Duration::from_secs(5)).await;

    // Build RPC modules - only txpool and eth pubsub
    let executor = Box::new(TokioTaskExecutor::default());

    // Create minimal EthApi for pubsub (we only need pool access)
    let eth_api = EthApiBuilder::new(
        client.clone(),
        pool.clone(),
        reth_ethereum::network::api::noop::NoopNetwork::default(),
        reth_ethereum::evm::EthEvmConfig::new(chain_spec.clone()),
    )
    .build();

    // Configure which transports to enable
    let mut module_config = TransportRpcModuleConfig::default();
    if args.http {
        module_config = module_config.with_http([RethRpcModule::Txpool, RethRpcModule::Eth]);
        info!("HTTP RPC enabled at {}", args.http_addr);
    }
    if args.ws {
        module_config = module_config.with_ws([RethRpcModule::Txpool, RethRpcModule::Eth]);
        info!("WebSocket RPC enabled at {}", args.ws_addr);
    }

    // Build RPC modules using the builder
    let rpc_modules = RpcModuleBuilder::default()
        .with_provider(client)
        .with_pool(pool.clone())
        .with_noop_network()
        .with_executor(executor.clone())
        .with_evm_config(reth_ethereum::evm::EthEvmConfig::new(chain_spec.clone()))
        .with_consensus(reth_ethereum::consensus::EthBeaconConsensus::new(chain_spec))
        .build(module_config, eth_api);

    // Start RPC server
    let mut server_config = RpcServerConfig::default();
    if args.http {
        server_config = server_config
            .with_http(jsonrpsee::server::ServerConfigBuilder::default())
            .with_http_address(args.http_addr);
    }
    if args.ws {
        server_config = server_config
            .with_ws(jsonrpsee::server::ServerConfigBuilder::default())
            .with_ws_address(args.ws_addr);
    }

    let _handle = server_config.start(&rpc_modules).await?;

    info!("Mempool-only node started!");
    info!("Available RPC endpoints:");
    info!("  - txpool_status");
    info!("  - txpool_inspect");
    info!("  - txpool_content");
    info!("  - txpool_contentFrom");
    info!("  - eth_subscribe (pendingTransactions)");

    // Monitor transaction pool
    let mut txs = pool.pending_transactions_listener_for(TransactionListenerKind::All);
    tokio::spawn(async move {
        let mut count = 0u64;
        while let Some(_tx) = txs.recv().await {
            count += 1;
            if count % 100 == 0 {
                info!("Received {} transactions so far", count);
            }
        }
    });

    // Keep running
    tokio::signal::ctrl_c().await?;
    info!("Shutting down...");

    Ok(())
}

