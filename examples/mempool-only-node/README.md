# Mempool-Only Node

一个仅提供内存池（mempool）交易信息的轻量级节点。

## 功能

这个节点**只**实现以下功能：

- ✅ 连接到 BSC P2P 网络接收交易 gossip
- ✅ 维护内存中的交易池（不做状态验证）
- ✅ 提供 RPC 接口查询 mempool：
  - `txpool_status` - 获取交易池状态
  - `txpool_inspect` - 检查交易池内容
  - `txpool_content` - 获取所有交易
  - `txpool_contentFrom` - 获取指定地址的交易
  - `eth_subscribe` (pendingTransactions) - 订阅新的 pending 交易

**不实现**的功能：
- ❌ 区块同步
- ❌ 状态验证
- ❌ 其他区块链数据查询

## 使用场景

- 测试不同 VPS 接收 mempool 交易的延迟
- 监控 BSC 网络上的 pending 交易
- 作为 mempool 数据源供其他服务使用

## 运行

### 编译

```bash
cargo build --release -p example-mempool-only-node
```

### 启动

```bash
# 启动 HTTP 和 WebSocket RPC 服务器
cargo run --release -p example-mempool-only-node -- --http --ws

# 自定义端口
cargo run --release -p example-mempool-only-node -- \
  --http \
  --http-addr 0.0.0.0:8545 \
  --ws \
  --ws-addr 0.0.0.0:8546 \
  --p2p-addr 0.0.0.0:30303
```

### 命令行参数

- `--http` - 启用 HTTP RPC 服务器（默认：127.0.0.1:8545）
- `--ws` - 启用 WebSocket RPC 服务器（默认：127.0.0.1:8546）
- `--http-addr <ADDR>` - HTTP 服务器地址
- `--ws-addr <ADDR>` - WebSocket 服务器地址
- `--p2p-addr <ADDR>` - P2P 监听地址（默认：0.0.0.0:30303）

## RPC 使用示例

### 1. 查询交易池状态

```bash
curl -X POST http://localhost:8545 \
  -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","method":"txpool_status","params":[],"id":1}'
```

响应示例：
```json
{
  "jsonrpc": "2.0",
  "result": {
    "pending": 1234,
    "queued": 56
  },
  "id": 1
}
```

### 2. 获取所有交易的完整信息（包括 data、value 等）

```bash
curl -X POST http://localhost:8545 \
  -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","method":"txpool_content","params":[],"id":1}'
```

响应包含完整的交易信息：
- `hash` - 交易哈希
- `from` - 发送地址
- `to` - 接收地址（如果是合约创建则为 null）
- `value` - 转账金额（wei）
- `data` - 交易数据（hex 编码）
- `gas` - Gas 限制
- `gasPrice` - Gas 价格
- `maxFeePerGas` - 最大费用（EIP-1559）
- `maxPriorityFeePerGas` - 最大优先费用（EIP-1559）
- `nonce` - 交易 nonce
- `chainId` - 链 ID（BSC 为 56）
- 等等...

### 3. 获取指定地址的交易

```bash
curl -X POST http://localhost:8545 \
  -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","method":"txpool_contentFrom","params":["0x..."],"id":1}'
```

### 4. 订阅新的 pending 交易（WebSocket）

#### 只订阅交易哈希

```javascript
const ws = new WebSocket('ws://localhost:8546');
ws.on('open', () => {
  ws.send(JSON.stringify({
    jsonrpc: '2.0',
    method: 'eth_subscribe',
    params: ['newPendingTransactions'],
    id: 1
  }));
});

ws.on('message', (data) => {
  const msg = JSON.parse(data);
  console.log('New transaction hash:', msg.params.result);
});
```

#### 订阅完整交易对象（包含所有字段）

```javascript
const ws = new WebSocket('ws://localhost:8546');
ws.on('open', () => {
  ws.send(JSON.stringify({
    jsonrpc: '2.0',
    method: 'eth_subscribe',
    params: ['newPendingTransactions', true],  // true 表示返回完整交易对象
    id: 1
  }));
});

ws.on('message', (data) => {
  const msg = JSON.parse(data);
  if (msg.params && msg.params.result) {
    const tx = msg.params.result;
    console.log('New transaction:', {
      hash: tx.hash,
      from: tx.from,
      to: tx.to,
      value: tx.value,
      data: tx.input,  // 交易数据
      gas: tx.gas,
      gasPrice: tx.gasPrice,
      nonce: tx.nonce
    });
  }
});
```

## 常见问题

### 1. 能否获取交易的完整信息（data、value 等）？

**可以！** 通过以下方式获取：

- **`txpool_content`** - 返回所有交易的完整信息，包括：
  - `data` (字段名是 `input`) - 交易数据
  - `value` - 转账金额
  - `from` - 发送地址
  - `to` - 接收地址
  - `gas`, `gasPrice`, `maxFeePerGas` - Gas 相关
  - `nonce` - 交易序号
  - 等等所有字段

- **`eth_subscribe` (newPendingTransactions, true)** - 订阅时传入 `true` 可获取完整交易对象

### 2. 这是 BSC 网络吗？

**是的！** 节点已配置为连接 BSC 主网：
- Chain ID: 56
- 使用 BSC 主网的 bootnodes
- 支持 BSC 的所有硬分叉

### 3. 内存池里的交易会存放多久？

交易在内存池中的保留时间取决于：

1. **Pending 交易**：
   - 由于节点**不做区块同步**，无法知道交易是否已被挖出
   - 因此 pending 交易会一直保留在池中，直到：
     - 达到交易池大小限制（默认配置）
     - 被更好的交易替换（相同 nonce 但更高 gas price）
     - 节点重启

2. **Queued 交易**：
   - 默认最大保留时间：**3 小时**（`MAX_QUEUED_TRANSACTION_LIFETIME`）
   - 超过 3 小时的 queued 交易会被自动清理

3. **交易池大小限制**：
   - 默认每个子池（pending/queued/basefee/blob）最多 **10,000 笔交易**
   - 或每个子池总大小不超过 **20MB**
   - 超出限制时，会丢弃最差的交易（gas price 最低的）
   - 可以通过修改代码中的 `PoolConfig` 来自定义这些限制

**建议**：如果需要更准确的交易状态，可以定期调用外部 API 检查交易是否已上链，然后手动清理。

## 节点发现机制

**是的，除了配置的 BSC bootnodes，节点还会自动发现和连接其他节点！**

节点使用以下机制发现更多节点：

1. **Discv4 (Discovery v4)** - 默认启用
   - 首先连接到配置的 6 个 BSC bootnodes
   - 通过 bootnodes 进行节点发现查询
   - 自动发现并连接网络中的其他 BSC 节点
   - 持续进行节点发现，维护活跃的 peer 连接

2. **节点发现流程**：
   ```
   启动 → 连接 bootnodes → 通过 bootnodes 发现更多节点 → 连接发现的节点 → 持续发现
   ```

3. **默认配置**：
   - 最大 outbound peers（主动连接）：100
   - 最大 inbound peers（接受连接）：30
   - 节点发现端口：30303 (UDP)

4. **如何禁用节点发现**（如果需要）：
   ```rust
   let net_cfg = NetworkConfig::<_, EthNetworkPrimitives>::builder(local_key)
       .boot_nodes(bsc_boot_nodes.clone())
       .set_head(head)
       .listener_addr(args.p2p_addr)
       .disable_discovery()  // 禁用节点发现，只连接 bootnodes
       .build(client.clone());
   ```

**优势**：
- 更多 peer 连接 = 更快收到交易
- 网络容错性更好（bootnodes 故障时仍可工作）
- 自动发现最近的节点，降低延迟

## 注意事项

1. **不做状态验证**：节点使用 `OkValidator`，接受所有收到的交易，不做余额、nonce 等状态检查
2. **不做区块同步**：无法知道交易是否已被挖出，交易会一直保留直到达到限制
3. **内存限制**：交易池有默认的大小限制，超出限制会丢弃最差的交易
4. **网络连接**：需要能够连接到 BSC 主网的 bootnodes，确保防火墙开放 30303 端口（TCP/UDP）
5. **节点发现**：默认启用 Discv4，会自动发现和连接更多节点，这有助于更快接收交易
6. **资源消耗**：相比全节点，资源消耗很小，但需要足够的网络带宽接收交易

## 技术实现

- 使用 `OkValidator` 作为交易验证器（接受所有交易）
- 使用 `InMemoryBlobStore` 存储 blob 交易数据
- 使用 `NoopProvider` 作为区块链状态提供者（不实际查询状态）
- 网络层只接收交易，不广播区块

