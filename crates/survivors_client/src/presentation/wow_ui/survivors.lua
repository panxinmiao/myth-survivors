-- Myth's game-specific layer over unmodified client FrameXML. No game API stubs.
-- SPDX-License-Identifier: MIT OR Apache-2.0
-- Keep UIParent.lua's ToggleGameMenu cancellation/window-close order. Its final
-- menu open belongs to the offline Game, which owns pause and platform settings.
local sourceShowUIPanel=ShowUIPanel
function ShowUIPanel(frame,force)
  if frame==GameMenuFrame then
    MythSurvivorsPanelRequest="pause"
    return
  end
  return sourceShowUIPanel(frame,force)
end

local hidden = {"MainMenuBarBackpackButton", "CharacterBag0Slot", "CharacterBag1Slot", "CharacterBag2Slot", "CharacterBag3Slot", "CharacterMicroButton", "SpellbookMicroButton", "TalentMicroButton", "QuestLogMicroButton", "SocialsMicroButton", "WorldMapMicroButton", "MainMenuMicroButton", "HelpMicroButton", "MainMenuBarPageNumber", "ActionBarUpButton", "ActionBarDownButton", "MainMenuBarPerformanceBar", "MainMenuBarPerformanceBarFrame", "MainMenuBarMaxLevelBar", "KeyRingButton", "ReputationWatchBar", "ExhaustionTick", "ExhaustionLevelFillBar", "PlayerFrameManaBar", "PlayerFrameManaBarText", "PlayerFrameGroupIndicator", "MiniMapTrackingFrame", "MiniMapMailFrame", "MiniMapBattlefieldFrame", "MiniMapMeetingStoneFrame", "GameTimeFrame", "TutorialFrame", "DurabilityFrame", "CastingBarFrame"}

-- Six spells, a separated racial slot, and the original character/talent
-- micro-buttons. Extend the source art with a cropped second segment.
function MythSurvivorsLayoutActionBar()
  MainMenuBar:ClearAllPoints()
  MainMenuBar:SetPoint("BOTTOM", UIParent, "BOTTOM", 0, 0)
  MainMenuBar:SetWidth(384)
  MainMenuBar:SetHeight(53)
  MainMenuExpBar:ClearAllPoints()
  MainMenuExpBar:SetPoint("TOP", MainMenuBar, "TOP", 0, 0)
  MainMenuExpBar:SetWidth(384)
  MainMenuBarTexture0:ClearAllPoints()
  MainMenuBarTexture0:SetPoint("BOTTOMLEFT", MainMenuBar, "BOTTOMLEFT", 0, 0)
  MainMenuXPBarTexture0:ClearAllPoints()
  MainMenuXPBarTexture0:SetPoint("BOTTOMLEFT", MainMenuExpBar, "BOTTOMLEFT", 0, 3)
  MainMenuBarTexture1:ClearAllPoints()
  MainMenuBarTexture1:SetPoint("BOTTOMLEFT",MainMenuBar,"BOTTOMLEFT",256,0)
  MainMenuBarTexture1:SetWidth(128)
  -- The right group uses the stock plain micro-button backing, not a repeat
  -- of the six spell wells. Each original button supplies its own metal rim.
  MainMenuBarTexture1:SetTexCoord(0.140625,0.640625,0.33203125,0.5)
  MainMenuBarTexture1:Show()
  MainMenuXPBarTexture1:ClearAllPoints()
  MainMenuXPBarTexture1:SetPoint("BOTTOMLEFT",MainMenuExpBar,"BOTTOMLEFT",256,3)
  MainMenuXPBarTexture1:SetWidth(128)
  MainMenuXPBarTexture1:SetTexCoord(0,0.5,0.54296875,0.58203125)
  MainMenuXPBarTexture1:Show()
  for i=2,3 do
    getglobal("MainMenuBarTexture"..i):Hide()
    getglobal("MainMenuXPBarTexture"..i):Hide()
  end
  MainMenuBarLeftEndCap:ClearAllPoints()
  MainMenuBarLeftEndCap:SetPoint("BOTTOMRIGHT", MainMenuBar, "BOTTOMLEFT", 32, 0)
  MainMenuBarRightEndCap:ClearAllPoints()
  MainMenuBarRightEndCap:SetPoint("BOTTOMLEFT", MainMenuBar, "BOTTOMRIGHT", -32, 0)
  for i=1,12 do
    local button=getglobal("ActionButton"..i)
    if button then
      button:ClearAllPoints()
      button:SetPoint("BOTTOMLEFT", MainMenuBar, "BOTTOMLEFT", 8+(i-1)*42, 4)
      if i<=6 then
        button.showgrid=1
        button:Show()
      elseif i==8 then
        button:SetPoint("BOTTOMLEFT",MainMenuBar,"BOTTOMLEFT",274,4)
        button.showgrid=1
        button:Show()
      else
        button:Hide()
      end
      local key=getglobal("ActionButton"..i.."HotKey")
      if key then key:SetText(""); key:Hide() end
    end
  end
  CharacterMicroButton:ClearAllPoints()
  CharacterMicroButton:SetPoint("BOTTOMLEFT",MainMenuBar,"BOTTOMLEFT",316,4)
  CharacterMicroButton:Enable()
  CharacterMicroButton:Show()
  TalentMicroButton:ClearAllPoints()
  TalentMicroButton:SetPoint("BOTTOMLEFT",CharacterMicroButton,"BOTTOMRIGHT",-3,0)
  TalentMicroButton:Enable()
  TalentMicroButton:Show()
  MainMenuExpBar.lockShow=1
  MainMenuBarExpText:SetText(string.format("%d / %d", UnitXP("player"), UnitXPMax("player")))
  MainMenuBarExpText:Show()
end

-- Original BuffFrame buttons, duration formatting, expiry pulse and tooltips.
-- Keep the original UIParent/TemporaryEnchantFrame anchor. The tally is movable.
SHOW_BUFF_DURATIONS="1"
BuffFrame:Show()
BuffButtons_UpdatePositions()
function MythSurvivorsRefreshBuffDurations()
  -- Stock UNIT_LEVEL hides talents below level 10, including target updates.
  -- Survivors' cross-run talent profile is available from the first level.
  TalentMicroButton:Enable()
  TalentMicroButton:Show()
  local previous=this
  for i=0,23 do
    local button=getglobal("BuffButton"..i)
    if button and button:IsShown() then
      this=button
      BuffButton_OnUpdate()
    end
  end
  this=previous
end

-- Enemy casting is a Survivors feed, drawn with the original casting bar art.
-- The host supplies both remaining and total from the active core hazard; the
-- widget has no OnUpdate clock, so pausing also freezes its fill and spark.
local cast=CreateFrame("StatusBar","MythEnemyCast",UIParent)
cast:SetWidth(260)
cast:SetHeight(11)
cast:SetPoint("TOP",UIParent,"TOP",0,-98)
cast:SetStatusBarTexture("Interface\\TargetingFrame\\UI-StatusBar")
cast:SetStatusBarColor(1,0.7,0)
local castBackground=cast:CreateTexture("MythEnemyCastBackground","BACKGROUND")
castBackground:SetAllPoints(cast)
castBackground:SetTexture(0.03,0.02,0.01,0.9)
local castBorder=cast:CreateTexture("MythEnemyCastBorder","ARTWORK")
castBorder:SetTexture("Interface\\CastingBar\\UI-CastingBar-Border")
castBorder:SetWidth(342)
castBorder:SetHeight(54)
castBorder:SetPoint("TOP",cast,"TOP",0,23)
local castSpark=cast:CreateTexture("MythEnemyCastSpark","OVERLAY")
castSpark:SetTexture("Interface\\CastingBar\\UI-CastingBar-Spark")
castSpark:SetBlendMode("ADD")
castSpark:SetWidth(24)
castSpark:SetHeight(24)
local castText=cast:CreateFontString("MythEnemyCastText","OVERLAY","GameFontHighlightSmall")
castText:SetPoint("CENTER",cast,"CENTER",0,0)
local castIcon=cast:CreateTexture("MythEnemyCastIcon","ARTWORK")
castIcon:SetWidth(18)
castIcon:SetHeight(18)
castIcon:SetPoint("RIGHT",cast,"LEFT",-9,0)
cast:Hide()
function MythSurvivorsCast(owner,name,icon,remaining,total)
  if not owner or remaining<=0 or total<=0 then cast:Hide(); return end
  local progress=math.max(0,math.min(1,1-remaining/total))
  cast:SetMinMaxValues(0,1)
  cast:SetValue(progress)
  castIcon:SetTexture(icon)
  castText:SetText(name.."   "..string.format("%.1f",remaining).."秒")
  castSpark:ClearAllPoints()
  castSpark:SetPoint("CENTER",cast,"LEFT",progress*260,0)
  cast:Show()
end

-- Source TargetFrame keeps the creature portrait, classification dragon,
-- health/status bar and tooltip behavior. The host supplies a real target unit.
TargetFrame:ClearAllPoints()
TargetFrame:SetPoint("TOPLEFT",UIParent,"TOPLEFT",250,-4)

local guardian = CreateFrame("StatusBar","MythGuardianHealth",UIParent)
guardian:SetWidth(350)
guardian:SetHeight(9)
guardian:SetPoint("TOP",UIParent,"TOP",0,-68)
guardian:SetStatusBarTexture("Interface\\TargetingFrame\\UI-StatusBar")
guardian:SetStatusBarColor(0.8,0.015,0.015)
guardian:SetBackdrop({bgFile="Interface\\Tooltips\\UI-Tooltip-Background",edgeFile="Interface\\Tooltips\\UI-Tooltip-Border",tile=true,tileSize=16,edgeSize=4,insets={left=1,right=1,top=1,bottom=1}})
guardian:SetBackdropColor(0.1,0,0,0.95)
local guardianName=guardian:CreateFontString("MythGuardianName","OVERLAY","GameFontNormal")
guardianName:SetPoint("BOTTOM",guardian,"TOP",0,3)
guardianName:SetTextColor(1,0.25,0.1)
guardian:Hide()
function MythSurvivorsGuardian(name,hp,maximum)
  if not name or hp<=0 then guardian:Hide(); return end
  guardianName:SetText(name)
  guardian:SetMinMaxValues(0,maximum)
  guardian:SetValue(hp)
  guardian:Show()
end

-- Preserve stock PaperDoll artwork, slots, model rotation and close/tab widgets.
-- Survivors has different combat statistics from WoW's realm character sheet.
local mythStats={"CharacterStatFrame1", "CharacterStatFrame2", "CharacterStatFrame3",
  "CharacterStatFrame4", "CharacterStatFrame5", "CharacterArmorFrame",
  "CharacterAttackFrame", "CharacterDamageFrame", "CharacterAttackPowerFrame",
  "CharacterRangedAttackFrame", "CharacterRangedDamageFrame", "CharacterRangedAttackPowerFrame"}
local mythStatsValues={}
local function applyMythStats()
  for i,name in ipairs(mythStats) do
    -- WoW Lua 5.0 shares the loop variable and clears it at loop termination.
    local statIndex=i
    local label=getglobal(name.."Label")
    local value=getglobal(name.."StatText")
    local frame=getglobal(name)
    if label and mythStatsValues[i*2-1] then label:SetText(mythStatsValues[i*2-1]..":"); label:SetTextColor(1,0.82,0) end
    if value and mythStatsValues[i*2] then value:SetText(mythStatsValues[i*2]); value:SetTextColor(1,1,1) end
    if frame then
      frame:SetScript("OnEnter",function()
        GameTooltip:SetOwner(this,"ANCHOR_RIGHT")
        GameTooltip:SetText((mythStatsValues[statIndex*2-1] or "")..": "..(mythStatsValues[statIndex*2] or ""),1,0.82,0)
        GameTooltip:Show()
      end)
      frame:SetScript("OnLeave",function() GameTooltip:Hide() end)
    end
  end
end
function MythSurvivorsCharacterStats(...)
  mythStatsValues=arg
  applyMythStats()
end
-- Stock OnShow repaints the realm's Strength/Agility values. Reapply the last
-- host snapshot after it finishes, including a one-shot offscreen capture.
local stockPaperDollOnShow=PaperDollFrame_OnShow
function PaperDollFrame_OnShow()
  stockPaperDollOnShow()
  applyMythStats()
  for i=1,5 do local f=getglobal("MagicResFrame"..i); if f then f:Hide() end end
end

-- Combat paper doll is a read-only snapshot. Persistent equipment changes are
-- submitted through the armory's core commands, never WoW's realm cursor verbs.
for _,slot in ipairs({"Head","Neck","Shoulder","Back","Chest","Shirt","Tabard","Wrist","Hands","Waist","Legs","Feet","Finger0","Finger1","Trinket0","Trinket1","MainHand","SecondaryHand","Ranged","Ammo"}) do
  local button=getglobal("Character"..slot.."Slot")
  if button then
    button:RegisterForDrag()
    button:SetScript("OnClick",nil)
    button:SetScript("OnDragStart",nil)
    button:SetScript("OnReceiveDrag",nil)
  end
end
CharacterModelFrame:SetScript("OnMouseUp",nil)

local adventure=CreateFrame("Frame","MythAdventureStatsFrame",PaperDollFrame)
adventure:SetWidth(208)
adventure:SetHeight(191)
adventure:SetPoint("TOPLEFT",CharacterFrame,"TOPRIGHT",-30,-12)
adventure:SetBackdrop({bgFile="Interface\\Tooltips\\UI-Tooltip-Background",edgeFile="Interface\\Tooltips\\UI-Tooltip-Border",tile=true,tileSize=16,edgeSize=16,insets={left=4,right=4,top=4,bottom=4}})
adventure:SetBackdropColor(0.03,0.025,0.015,0.9)
local adventureTitle=adventure:CreateFontString("MythAdventureTitle","OVERLAY","GameFontNormal")
adventureTitle:SetPoint("TOP",adventure,"TOP",0,-12)
adventureTitle:SetText("冒险属性")
local adventureRows={}
for i=1,9 do
  local label=adventure:CreateFontString("MythAdventureLabel"..i,"OVERLAY","GameFontNormalSmall")
  label:SetPoint("TOPLEFT",adventure,"TOPLEFT",12,-33-(i-1)*16)
  local value=adventure:CreateFontString("MythAdventureValue"..i,"OVERLAY","GameFontHighlightSmall")
  value:SetPoint("TOPRIGHT",adventure,"TOPRIGHT",-12,-33-(i-1)*16)
  adventureRows[i]={label,value}
end
function MythSurvivorsAdventureStats(...)
  local values=arg
  for i,row in ipairs(adventureRows) do
    row[1]:SetText((values[i*2-1] or "")..":")
    row[2]:SetText(values[i*2] or "")
  end
end

function MythSurvivorsHideUnavailable()
  SHOW_BUFF_DURATIONS="1"
  BuffFrame:Show()
  for _, name in ipairs(hidden) do
    local f = getglobal(name)
    if f and name~="PlayerFrameManaBar" and name~="PlayerFrameManaBarText"
      and name~="CharacterMicroButton" and name~="TalentMicroButton" then f:Hide() end
  end
  PlayerFrameManaBar:Show()
  PlayerFrameManaBarText:Show()
  for i=1,7 do
    local chat=getglobal("ChatFrame"..i)
    local tab=getglobal("ChatFrame"..i.."Tab")
    if chat then chat:Hide() end
    if tab then tab:Hide() end
  end
  if ChatFrameMenuButton then ChatFrameMenuButton:Hide() end
  MythSurvivorsLayoutActionBar()
end
local gate=CreateFrame("Frame", "MythSurvivorsUiGate", UIParent)
gate:RegisterEvent("PLAYER_ENTERING_WORLD")
gate:RegisterEvent("VARIABLES_LOADED")
gate:SetScript("OnEvent",MythSurvivorsHideUnavailable)
MythSurvivorsHideUnavailable()
if PlayerFrame then PlayerFrame:SetMovable(false); PlayerFrame:Show() end
if MinimapCluster then MinimapCluster:Show() end
if MinimapZoneText then MinimapZoneText:SetText(GetMinimapZoneText()) end
if MainMenuExpBar then MainMenuExpBar:Show() end
for i=1,12 do
  local button=getglobal("ActionButton"..i)
  if button then
    button:RegisterForDrag()
    button:SetScript("OnClick",nil)
    local key=getglobal("ActionButton"..i.."HotKey")
    if key then key:SetText("") end
  end
end

-- A local intent consumed and cleared by the Myth host. This never invokes a
-- network request, awards points, mutates talents or abandons an active run.
TalentMicroButton:SetScript("OnClick",function()
  MythSurvivorsPanelRequest="talents"
end)
TalentMicroButton:SetScript("OnEnter",function()
  GameTooltip:SetOwner(this,"ANCHOR_RIGHT")
  GameTooltip:SetText("天赋",1,0.82,0)
  GameTooltip:AddLine("查看职业天赋；战斗中暂停查看，军械库中分配。",1,1,1,1)
  GameTooltip:Show()
end)
TalentMicroButton:SetScript("OnLeave",function() GameTooltip:Hide() end)
ActionButton8.mythName="感知"
ActionButton8.mythDescription="人类种族技能，由战斗系统自动触发。"
function MythSurvivorsSetRacialSlot(name,description)
  ActionButton8.mythName=name
  ActionButton8.mythDescription=description
end
ActionButton8:SetScript("OnEnter",function()
  GameTooltip:SetOwner(this,"ANCHOR_RIGHT")
  GameTooltip:SetText(ActionButton8.mythName.." — 种族",1,0.82,0)
  GameTooltip:AddLine(ActionButton8.mythDescription,1,1,1,1)
  GameTooltip:Show()
end)
ActionButton8:SetScript("OnLeave",function() GameTooltip:Hide() end)

function MythSurvivorsRefreshBars()
  -- The offline client has no realm's full entry/event cascade. Refresh the
  -- original widgets from the real host APIs after each core value change.
  MainMenuExpBar_Update()
  MainMenuExpBar:Show()
  MainMenuBarOverlayFrame:Show()
  MainMenuBarMaxLevelBar:Hide()
  UnitFrameHealthBar_Update(PlayerFrameHealthBar,"player")
  TextStatusBar_UpdateTextString(PlayerFrameHealthBar)
  PlayerFrameHealthBar:Show()
  PlayerFrameHealthBarText:Show()
  -- Stock UnitFrame.lua owns the resource color, localized prefix and tooltip.
  -- Its ManaBarColor includes Energy/Focus as well as Mana/Rage; a binary
  -- class/name choice would overwrite Rogue and shapeshifted Druid labels.
  UnitFrameManaBar_Update(PlayerFrameManaBar,"player")
  UnitFrame_UpdateManaType(PlayerFrame)
  TextStatusBar_UpdateTextString(PlayerFrameManaBar)
  PlayerFrameManaBar:Show()
  PlayerFrameManaBarText:Show()
  MythSurvivorsLayoutActionBar()
end
-- Acquisition order and real numerical descriptions come from the core snapshot.
function MythSurvivorsSetSpellSlot(i,name,description)
  local button=getglobal("ActionButton"..i)
  if button then
    button.mythName=name
    button.mythDescription=description
  end
end
for i=1,6 do
  local button=getglobal("ActionButton"..i)
  if button then
    button.mythName=""
    button.mythDescription=""
    button:SetScript("OnEnter",function()
      if this.mythName=="" then return end
      GameTooltip:SetOwner(this,"ANCHOR_RIGHT")
      GameTooltip:SetText(this.mythName.." — 自动施法",1,0.82,0)
      GameTooltip:AddLine(this.mythDescription,1,1,1,1)
      GameTooltip:AddLine("冷却结束后由战斗系统自动释放。",0.6,0.8,1,1)
      GameTooltip:Show()
    end)
    button:SetScript("OnLeave",function() GameTooltip:Hide() end)
  end
end
