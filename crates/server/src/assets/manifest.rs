//! 家具的 manifest：`core/src/assets/manifestUtils.ts`（manifest 展開成家具清單、旋轉／狀態／動畫群組）與
//! `core/src/assets/types.ts`（型別），加上 `assetLoader.ts` 裡「單一素材 manifest」那一段。純函式。
//!
//! manifest 是使用者也能給的 JSON（外部素材資料夾），TS 端不驗證，直接把欄位值原樣放進家具目錄送給前端。
//! 所以這裡的欄位都是 `Option<Value>`：None＝JS 的 undefined（JSON.stringify 省略），`Some(Null)`＝null（照送）。
//! 判斷照 JS 的真假值與 `??`（[`super::js`]），輸出的欄位順序跟 TS 物件字面量的順序一樣（[`FurnitureAsset`] 的宣告順序），
//! 這樣序列化出來的家具目錄跟 Node 逐位元組相同。

use serde::Serialize;
use serde_json::{Map, Value};

use super::js;

/// 家具目錄的一項（TS 的 `FurnitureAsset`）。欄位順序＝TS 建立物件時的順序，不要改。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FurnitureAsset {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub footprint_w: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub footprint_h: Option<Value>,
    pub is_desk: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_place_on_walls: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_place_on_surfaces: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background_tiles: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_id: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orientation: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<Value>,
    /// TS 只在真值時寫 `mirrorSide: true`。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mirror_side: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation_scheme: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub animation_group: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<Value>,
}

/// TS 在 manifest 結構不對時丟的錯（TypeError、members 不能走訪）。呼叫端略過整個資料夾。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ManifestError {
    #[error("manifest is null")]
    NullManifest,
    #[error("a member is not an object")]
    MemberNotObject,
    #[error("group.members is not iterable")]
    MembersNotIterable,
}

/// 從父群組往下傳的屬性（TS 的 `InheritedProps`）。
#[derive(Debug, Clone, Default)]
struct Inherited {
    group_id: Option<Value>,
    name: Option<Value>,
    category: Option<Value>,
    can_place_on_walls: Option<Value>,
    can_place_on_surfaces: Option<Value>,
    background_tiles: Option<Value>,
    orientation: Option<Value>,
    state: Option<Value>,
    rotation_scheme: Option<Value>,
    animation_group: Option<String>,
}

/// 讀 JS 物件的屬性：非物件（字串、數字、陣列）的屬性都是 undefined。值的物件 key 排成 JS 順序（原樣轉送時才一致）。
fn prop(value: &Value, key: &str) -> Option<Value> {
    value.as_object().and_then(|m| m.get(key)).cloned().map(js::with_js_key_order)
}

fn prop_ref<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.as_object().and_then(|m: &'a Map<String, Value>| m.get(key))
}

fn is_str(value: Option<&Value>, expected: &str) -> bool {
    value.and_then(Value::as_str) == Some(expected)
}

/// 一個家具資料夾的 `manifest.json` → 家具項目（每個有自己的 PNG 檔名）。`assetLoader.ts` 的
/// `loadFurnitureAssets` 裡建 inherited、分「單一素材／群組」那一段。
pub fn flatten_furniture_manifest(manifest: &Value) -> Result<Vec<FurnitureAsset>, ManifestError> {
    // TS 讀 manifest.id 時 null 會丟 TypeError；其他非物件值的屬性只是 undefined
    if manifest.is_null() {
        return Err(ManifestError::NullManifest);
    }
    let inherited = Inherited {
        group_id: prop(manifest, "id"),
        name: prop(manifest, "name"),
        category: prop(manifest, "category"),
        can_place_on_walls: prop(manifest, "canPlaceOnWalls"),
        can_place_on_surfaces: prop(manifest, "canPlaceOnSurfaces"),
        background_tiles: prop(manifest, "backgroundTiles"),
        ..Inherited::default()
    };
    if is_str(prop_ref(manifest, "type"), "asset") {
        // 單一素材：file 預設是 `${id}.png`
        let id = prop(manifest, "id");
        let file = js::nullish_or(prop_ref(manifest, "file"), None)
            .cloned()
            .map(js::with_js_key_order)
            .unwrap_or_else(|| Value::String(format!("{}.png", js::to_js_string(id.as_ref()))));
        return Ok(vec![FurnitureAsset {
            id: id.clone(),
            name: inherited.name.clone(),
            label: inherited.name.clone(),
            category: inherited.category.clone(),
            file: Some(file),
            width: prop(manifest, "width"),
            height: prop(manifest, "height"),
            footprint_w: prop(manifest, "footprintW"),
            footprint_h: prop(manifest, "footprintH"),
            is_desk: is_str(inherited.category.as_ref(), "desks"),
            can_place_on_walls: inherited.can_place_on_walls,
            can_place_on_surfaces: inherited.can_place_on_surfaces,
            background_tiles: inherited.background_tiles,
            group_id: id,
            ..FurnitureAsset::default()
        }]);
    }
    // 群組：根群組只有 groupType、rotationScheme、members（沒有 orientation／state）
    let root_scheme = prop(manifest, "rotationScheme");
    let inherited = Inherited {
        rotation_scheme: if js::truthy(root_scheme.as_ref()) { root_scheme.clone() } else { None },
        ..inherited
    };
    let root = Group {
        group_type: prop(manifest, "groupType"),
        rotation_scheme: root_scheme,
        orientation: None,
        state: None,
        members: prop_ref(manifest, "members"),
    };
    flatten_group(&root, &inherited)
}

/// 群組節點裡用得到的欄位。
struct Group<'a> {
    group_type: Option<Value>,
    rotation_scheme: Option<Value>,
    orientation: Option<Value>,
    state: Option<Value>,
    members: Option<&'a Value>,
}

/// `flattenManifest(node, inherited)`。
fn flatten_node(node: &Value, inherited: &Inherited) -> Result<Vec<FurnitureAsset>, ManifestError> {
    // null 的 `.type` 會丟 TypeError；其他非物件（數字、字串、陣列）會走群組分支，接著因為沒有 members 失敗
    if !node.is_object() {
        return Err(ManifestError::MemberNotObject);
    }
    if is_str(prop_ref(node, "type"), "asset") {
        return Ok(vec![leaf_asset(node, inherited)]);
    }
    let group = Group {
        group_type: prop(node, "groupType"),
        rotation_scheme: prop(node, "rotationScheme"),
        orientation: prop(node, "orientation"),
        state: prop(node, "state"),
        members: prop_ref(node, "members"),
    };
    flatten_group(&group, inherited)
}

fn leaf_asset(node: &Value, inherited: &Inherited) -> FurnitureAsset {
    // 節點自己的 orientation／state 優先（??），再用繼承的；只有真值才寫進去
    let orientation = js::nullish_or(prop_ref(node, "orientation"), inherited.orientation.as_ref()).cloned();
    let state = js::nullish_or(prop_ref(node, "state"), inherited.state.as_ref()).cloned();
    let keep_truthy = |v: Option<Value>| if js::truthy(v.as_ref()) { v.map(js::with_js_key_order) } else { None };
    FurnitureAsset {
        id: prop(node, "id"),
        name: inherited.name.clone(),
        label: inherited.name.clone(),
        category: inherited.category.clone(),
        file: prop(node, "file"),
        width: prop(node, "width"),
        height: prop(node, "height"),
        footprint_w: prop(node, "footprintW"),
        footprint_h: prop(node, "footprintH"),
        is_desk: is_str(inherited.category.as_ref(), "desks"),
        can_place_on_walls: inherited.can_place_on_walls.clone(),
        can_place_on_surfaces: inherited.can_place_on_surfaces.clone(),
        background_tiles: inherited.background_tiles.clone(),
        group_id: inherited.group_id.clone(),
        orientation: keep_truthy(orientation),
        state: keep_truthy(state),
        mirror_side: js::truthy(prop_ref(node, "mirrorSide")).then_some(true),
        rotation_scheme: keep_truthy(inherited.rotation_scheme.clone()),
        animation_group: inherited.animation_group.clone().filter(|g| !g.is_empty()),
        // `frame !== undefined`：null 也照送
        frame: prop(node, "frame"),
    }
}

/// `for (const member of group.members)` 能走訪的東西：陣列，或字串（每個字元是一個成員，接著會失敗）。
fn members_of(members: Option<&Value>) -> Result<Vec<Value>, ManifestError> {
    match members {
        Some(Value::Array(items)) => Ok(items.clone()),
        Some(Value::String(s)) => Ok(s.chars().map(|c| Value::String(c.to_string())).collect()),
        _ => Err(ManifestError::MembersNotIterable),
    }
}

fn flatten_group(group: &Group<'_>, inherited: &Inherited) -> Result<Vec<FurnitureAsset>, ManifestError> {
    let child = child_props(group, inherited);
    members_of(group.members)?.iter().try_fold(Vec::new(), |mut acc, member| {
        acc.extend(flatten_node(member, &child)?);
        Ok(acc)
    })
}

/// 群組傳給子節點的屬性（每個子節點都一樣，所以算一次）。
fn child_props(group: &Group<'_>, inherited: &Inherited) -> Inherited {
    let group_type = group.group_type.as_ref();
    let mut child = inherited.clone();
    if is_str(group_type, "rotation") && js::truthy(group.rotation_scheme.as_ref()) {
        child.rotation_scheme = group.rotation_scheme.clone();
    }
    if is_str(group_type, "state") {
        if js::truthy(group.orientation.as_ref()) {
            child.orientation = group.orientation.clone();
        }
        if js::truthy(group.state.as_ref()) {
            child.state = group.state.clone();
        }
    }
    if is_str(group_type, "animation") {
        // 動畫群組的 id：`${groupId}_${方向}_${狀態}` 轉大寫
        let empty = Value::String(String::new());
        let orient = js::nullish_or(group.orientation.as_ref(), inherited.orientation.as_ref()).unwrap_or(&empty);
        let state = js::nullish_or(group.state.as_ref(), inherited.state.as_ref()).unwrap_or(&empty);
        child.animation_group = Some(
            format!(
                "{}_{}_{}",
                js::to_js_string(inherited.group_id.as_ref()),
                js::to_js_string(Some(orient)),
                js::to_js_string(Some(state))
            )
            .to_uppercase(),
        );
        if js::truthy(group.state.as_ref()) {
            child.state = group.state.clone();
        }
    }
    if js::truthy(group.orientation.as_ref()) && !js::truthy(child.orientation.as_ref()) {
        child.orientation = group.orientation.clone();
    }
    child
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn flat(manifest: Value) -> Vec<Value> {
        flatten_furniture_manifest(&manifest).unwrap().iter().map(|a| serde_json::to_value(a).unwrap()).collect()
    }

    #[test]
    fn single_asset_defaults_file_to_id_png_and_keeps_ts_field_order() {
        let assets = flatten_furniture_manifest(&json!({
            "id": "BIN", "name": "垃圾桶", "category": "misc", "type": "asset",
            "canPlaceOnWalls": false, "canPlaceOnSurfaces": false, "backgroundTiles": 0,
            "width": 16, "height": 16, "footprintW": 1, "footprintH": 1
        }))
        .unwrap();
        assert_eq!(
            serde_json::to_string(&assets).unwrap(),
            r#"[{"id":"BIN","name":"垃圾桶","label":"垃圾桶","category":"misc","file":"BIN.png","width":16,"height":16,"footprintW":1,"footprintH":1,"isDesk":false,"canPlaceOnWalls":false,"canPlaceOnSurfaces":false,"backgroundTiles":0,"groupId":"BIN"}]"#
        );
    }

    #[test]
    fn rotation_state_and_animation_groups_flatten_like_ts() {
        // PC 的 manifest（dist/assets/furniture/PC）
        let assets = flat(json!({
            "id": "PC", "name": "電腦", "category": "electronics", "type": "group", "groupType": "rotation",
            "rotationScheme": "3-way-mirror", "canPlaceOnWalls": false, "canPlaceOnSurfaces": true, "backgroundTiles": 1,
            "members": [
                { "type": "group", "groupType": "state", "orientation": "front", "members": [
                    { "type": "group", "groupType": "animation", "state": "on", "members": [
                        { "type": "asset", "id": "PC_FRONT_ON_1", "file": "PC_FRONT_ON_1.png", "width": 16, "height": 32, "footprintW": 1, "footprintH": 2, "frame": 0 }
                    ]},
                    { "type": "asset", "id": "PC_FRONT_OFF", "file": "PC_FRONT_OFF.png", "width": 16, "height": 32, "footprintW": 1, "footprintH": 2, "state": "off" }
                ]},
                { "type": "asset", "id": "PC_SIDE", "file": "PC_SIDE.png", "width": 16, "height": 32, "footprintW": 1, "footprintH": 2, "orientation": "side", "mirrorSide": true }
            ]
        }));
        assert_eq!(assets[0]["animationGroup"], json!("PC_FRONT_ON"));
        assert_eq!(assets[0]["state"], json!("on"));
        assert_eq!(assets[0]["orientation"], json!("front"));
        assert_eq!(assets[0]["rotationScheme"], json!("3-way-mirror"));
        assert_eq!(assets[0]["frame"], json!(0));
        assert_eq!(assets[1]["state"], json!("off"));
        assert!(assets[1].get("animationGroup").is_none());
        assert_eq!(assets[2]["mirrorSide"], json!(true));
        assert_eq!(assets[2]["orientation"], json!("side"));
        assert!(assets[2].get("state").is_none());
    }

    #[test]
    fn js_semantics_for_odd_values() {
        let assets = flat(json!({
            "id": 5, "name": null, "category": "desks", "type": "group", "groupType": "rotation",
            "members": [
                { "type": "group", "groupType": "animation", "members": [
                    { "type": "asset", "id": "A", "frame": null, "orientation": "", "mirrorSide": 0 }
                ]}
            ]
        }));
        // 樣板字串：groupId 5、方向與狀態都是空字串 → "5__"
        assert_eq!(assets[0]["animationGroup"], json!("5__"));
        assert_eq!(assets[0]["frame"], json!(null));
        assert_eq!(assets[0]["name"], json!(null));
        assert_eq!(assets[0]["isDesk"], json!(true));
        assert!(assets[0].get("orientation").is_none());
        assert!(assets[0].get("mirrorSide").is_none());
        // 沒有寬高 → 不出現（undefined）
        assert!(assets[0].get("width").is_none());
    }

    #[test]
    fn broken_structures_fail_like_ts() {
        assert_eq!(flatten_furniture_manifest(&json!(null)), Err(ManifestError::NullManifest));
        assert_eq!(flatten_furniture_manifest(&json!({ "type": "group" })), Err(ManifestError::MembersNotIterable));
        assert_eq!(flatten_furniture_manifest(&json!({ "members": [null] })), Err(ManifestError::MemberNotObject));
        assert_eq!(flatten_furniture_manifest(&json!({ "members": [1] })), Err(ManifestError::MemberNotObject));
        assert_eq!(flatten_furniture_manifest(&json!({ "members": "" })), Ok(vec![]));
        assert_eq!(flatten_furniture_manifest(&json!({ "members": [] })), Ok(vec![]));
        // 非物件的 manifest：屬性都是 undefined → 群組分支 → 沒有 members
        assert_eq!(flatten_furniture_manifest(&json!([1, 2])), Err(ManifestError::MembersNotIterable));
    }
}
