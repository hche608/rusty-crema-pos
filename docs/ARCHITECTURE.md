# CremaPOS 项目架构设计与工程规范文档（v3.7 最终封版）

## 1. 项目定位与技术选型

* **项目代号**：`CremaPOS`（仓库 `rusty-crema-pos`，单店本地优先 Local-First 架构，涵盖咖啡吧台、前场橱窗熟食与后厨现做热食全业态，自适应单主机极简硬件与多终端扩展拓扑，预留平滑扩展至云端与多店的演进接口）
* **核心目标**：
  1. 构建一套可直接用于精品咖啡馆（Cafe & Kitchen）日常营业与店长运营管理的生产级 POS 系统；
  2. 结合 **Result Driven Development (RDD)** 与 **BDD/TDD + 全生命周期仿真压测自动化门禁**，在 AI Agent 辅助开发下保证强类型契约、真实测试覆盖与财务零误差。
* **技术栈选型**：
  * **核心后端（单店一体化服务）**：**Rust**（`axum` Web/WebSocket 服务 + `tokio` 异步运行时 + `serde` 序列化 + `rust-embed` 内嵌前端静态资源）。
  * **数据访问抽象层**：**SeaORM**（基于 `sqlx` 的异步 ORM，实现**测试环境运行 SQLite、生产环境按需切换 PostgreSQL** 的零业务代码改动抽象）。
  * **数据库策略与跨库铁律**：
    * **单店边缘部署 / BDD 自动化测试**：**SQLite**（开启 `WAL` 模式 + `synchronous = FULL` + `foreign_keys = ON` + 单写多读连接池分离）。
    * **云端集中部署 / 未来多店扩展**：**PostgreSQL**。
    * **跨库方言红线**：主键统一在 Rust 应用层生成 **UUIDv7**；时间统一存储 **UTC ISO-8601 字符串**；聚合查询统一使用 `COALESCE(CAST(SUM(col) AS BIGINT), 0)` 避免 PG `NUMERIC` 解码差异；并发控制严禁使用 `SELECT ... FOR UPDATE`，统一采用**原子条件更新（`UPDATE ... WHERE version = ?` / `stock >= ?`）**。
  * **硬件外设与通信**：
    * Trait 抽象隔离小票打印机、杯贴标签机、钱箱、扫码枪、刷卡终端（EFTPOS）；
    * 基于原生 **ESC/POS 指令集（`escpos` crate）** 直连热敏打印机与钱箱脉冲（`ESC p`），通过本地打印补偿队列实现硬件故障解耦；
    * 支持 **`SINGLE_STATION`（单主机 + 单打印机分区合并出票 + 内嵌迷你制作抽屉）** 与 **`MULTI_STATION`（多屏多机物理分单）** 配置化切换。

---

## 2. 系统功能边界与核心财务契约（Single-Store Production 全景）

### 2.1 六条不可违背的财务、税务与账期死口径
1. **全链路整数精度**：金额与小费全链路使用**整数“分”（`i64`）**，税率使用**基点（`tax_rate_bps`，如 `1500` 代表 `15.00%`）**，业务代码中严禁出现浮点数（`f32` / `f64`）。
2. **四层金额勾稽恒等式（兼容已支付补差）**：
   $$\text{实收净额 (Net Sales)} = \text{营业总额 (Gross Sales)} - \text{折扣减免 (Discounts)} + \text{补差净调整 (Adjustments)} - \text{退款总额 (Refunds)}$$
   * `gross_amount_cents` 锁定下单瞬间快照永不原地修改；
   * 补差金额全部沉淀在 `orders.adjustment_amount_cents` 与 `ORDER_EDITED` 流水；
   * **礼品卡售卡**计入预收负债（`Gift Card Liability`），不计入营业总额；实际核销消费时才确认营业收入；
   * **小费（`tip_amount_cents`）**属于代收付员工福利，**不计入 `Net Sales` 也不计入 GST 应税额**，单独归入支付清算总额与 `Tips Payable` 负债科目。
3. **补差改单（`OrderEdit`）与部分退款（`Partial Refund`）严格边界**：
   * `OrderEdit` 仅用于**未完成出品前的规格替换/升级加料（差额 >= 0 或同杯数换配料）**，同步更新未完成明细行的规格快照、成本快照与税额；
   * 凡涉及**减少商品数量或取消已支付单品**，统一强制走**部分退款流程**（累加 `refunded_amount_cents` 与 `order_items.refunded_quantity`），多件商品部分退款按累计比例法分摊余数，确保退满时零误差。
4. **混合支付原路退款优先级铁律**：
   * 每次退款必须关联 `order_payments.parent_payment_id`，强制校验**单笔原始支付子项累计退款总额 <= 该子项原始实付净额**；默认遵循**“礼品卡 / 电子支付优先原路退回，现金最后退回”**，防止礼品卡套现。
5. **行级折扣分摊、套餐分摊与税务拆解**：
   * 整单折扣按各明细行原价权重比例自动分摊至 `order_items.allocated_discount_cents`（余数归入金额最大行），得出 `net_line_amount_cents`，行级税额严格基于该行折后净额与 `tax_rate_bps` 计算（内含税反算：$\text{Tax} = \text{round}(\text{Net} \times \frac{\text{bps}}{10000 + \text{bps}})$）；
   * 套餐（`COMBO`）按子项单品原价权重分摊成交净额写入对应 `order_items`（`parent_combo_item_id` 关联）。
6. **按班次锁定营业日与闭店前置门禁**：
   * 开班时按 `cutoff_time` 锁定 `pos_sessions.business_date`，该班次内所有订单与 Z-Report 统一归属该营业日（单班次最长不超过 24 小时）；
   * 闭店（`Close Session`）时若存在未核销出品的 `IN_PROGRESS` 订单则硬性阻断（`409 Conflict`），未转正的过期 `parked_carts` 草稿自动归档清理并写入 `audit_logs`，未签退员工打卡记录自动按闭店时间截断并标记待审核；
   * **退款默认不回滚库存**：餐饮食品退款默认视为已制作或已损耗，不自动加回 `daily_stock_remaining` 或 `inventory_items`；会员集点按原单获得数等比例扣回。

---

## 3. 核心领域建模与数据库设计（28 张核心表 — v3.7 最终封版）

| 业务域 | 表名 | 核心职责与关键字段 |
| :--- | :--- | :--- |
| **全局配置** | `store_settings` | 门店全局配置单行表（`store_name`、`timezone`、`business_day_cutoff_time`、`tax_mode`、`default_tax_rate_bps`、`cash_rounding_cents`、`deployment_mode` 含 `SINGLE_STATION`/`MULTI_STATION`、`updated_at`） |
| **商品与组合** | `products` | 基础商品与套餐外壳（`product_type`、`base_price_cents`、`estimated_cost_cents`、`tax_rate_bps`、`prep_station` 含 `BAR`/`CABINET`/`KITCHEN`、`daily_stock_remaining`、`barcode`、`recipe_guide_markdown`、`is_sold_out`、`archived_at`） |
| | `modifier_groups` | 全局定制属性组模板（`min_select`、`max_select`） |
| | `modifiers` | 定制选项明细（`group_id`、`price_delta_cents`、`estimated_cost_cents`、`override_prep_station`、`is_sold_out`、`archived_at`） |
| | `product_modifier_groups` | 商品与属性组关联（含 `disabled_modifier_ids_json`） |
| | `combo_slots` | 套餐槽位定义（`required_qty`、`candidate_items_json`） |
| | `barcode_rules` | 智能条码路由规则（`prefix_pattern`、`target_action`、`priority`） |
| **购物车与交易** | `parked_carts` | 独立挂单购物车草稿表（`cart_tag`、`terminal_id`、`customer_id`、`items_snapshot_json`、`status` 含 `ACTIVE`/`CONVERTED`/`ABANDONED`、`version` 乐观锁、`expires_at`） |
| | `orders` | 正式订单主表（`client_order_id` 唯一幂等、`order_no`、`service_type`、`table_number`、`session_id`、`actor_id`、`business_date` 继承自所属班次、`order_status`、`fulfillment_status`、`gross/discount/adjustment/refunded/net/tax/tip_amount_cents`、`paid_at`、`brewing_started_at`、`ready_at`、`version` 乐观锁） |
| | `order_items` | 订单明细不可变快照（`parent_combo_item_id`、`product_name_snapshot`、`effective_prep_station`、`dining_option`、`course_no`、`fire_status`、`fired_at`、`unit_price_cents`、`allocated_discount_cents`、`net_line_amount_cents`、`cost_snapshot_cents`、`tax_rate_bps`、`tax_amount_cents`、`quantity`、`printed_quantity`、`prepared_quantity`、`refunded_quantity`、`allergy_alert`、`kitchen_note`、`modifiers_snapshot_json`、`customization_signature`） |
| | `order_payments` | 混合支付、补差与原路退款子表（`payment_method`、`amount_cents`、`tip_amount_cents`、`rounding_adjustment_cents`、`external_ref_no`、`parent_payment_id`） |
| | `order_events` | 按班次分链加密哈希财务流水单一事实表（`idempotency_key` 唯一索引、`session_id`、`session_seq`、`event_type`、`amount_delta_cents`、`business_date`、`actor_id`、`prev_event_hash`、`event_hash`、`reason`） |
| **硬件与扩展** | `print_jobs` | 小票、杯贴与钱箱脉冲异步补偿队列（`job_type` 含 `RECEIPT`/`CUP_LABEL`/`DRAWER_KICK`、`station`、`payload_json`、`status`、`retry_count`） |
| | `pos_terminals` | 收银终端设备注册表（绑定默认打印机、钱箱端口与默认工位） |
| | `sync_outbox` | 事务性发件箱（自增序列 `id`、`aggregate_type`、`event_payload_json`、`retry_count`、`synced_at`） |
| **店长运营与团队** | `staff_users` | 员工账号、角色权限与 PIN 码（`name`、`pin_hash`、`role` 含 `OWNER`/`MANAGER`/`BARISTA`、`hourly_rate_cents`、`archived_at`） |
| | `staff_time_entries` | 员工考勤与休息打卡流水（`staff_id`、`business_date`、`clock_in_at`、`clock_out_at`、`break_minutes`、`auto_closed`） |
| | `inventory_items` | 核心耗材安全库存与快速盘点表（`name`、`unit`、`current_qty`、`par_level_qty`、`last_counted_at`） |
| | `inventory_consumption_rules` | 商品/定制项/外带与核心耗材自动扣减规则表（`trigger_type`、`target_id`、`inventory_item_id`、`consume_qty`） |
| | `shift_notes` | 跨班次交接留言与待办表（`session_id`、`author_id`、`priority`、`content`、`acknowledged_by`、`acknowledged_at`） |
| **交班、储值与风控** | `pos_sessions` | 收银交班会话（`cashier_id`、`business_date` 班次锁定营业日、`config_snapshot_json`、`checklist_snapshot_json`、`opening_cash_cents`、`expected_cash_cents`、`counted_cash_cents`、`variance_cents`、`status`） |
| | `cash_drawer_movements` | 钱箱零钱存取与零星采购支出流水（`session_id`、`movement_type` 含 `CASH_IN`/`PETTY_EXPENSE`、`amount_cents`、`reason`） |
| | `customers` | 轻量会员与集点卡（`phone_or_code` 唯一、`stamp_balance`、`total_orders`） |
| | `gift_cards` | 预付储值礼品卡主表（`card_no` 唯一、`initial_balance_cents`、`current_balance_cents`、`status`、`expires_at`） |
| | `gift_card_transactions` | 礼品卡充值/消费/退回流水明细表（`gift_card_id`、`order_id`、`tx_type` 含 `ISSUE`/`TOPUP`/`REDEEM`/`REFUND`、`amount_delta_cents`、`balance_after_cents`、`created_at`） |
| | `waste_logs` | 内部消耗与报废损耗审计表（`business_date`、`waste_type` 含 `REMAKE`/`STAFF_DRINK`/`DIAL_IN`/`EXPIRED`、`product_id`、`quantity`、`estimated_cost_cents`、`actor_id`、`reason`） |
| | `daily_sequences` | 营业日原子取餐号发号器（`business_date` 主键、`last_seq`） |
| | `audit_logs` | 只增不改的敏感操作审计日志（`actor_id`、`approver_id`、`action_type`、`payload_json`） |
